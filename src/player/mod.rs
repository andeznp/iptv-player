//! Video playback: libmpv rendering into an egui panel through OpenGL.

pub mod mpv;

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TrySendError, channel, sync_channel};
use std::sync::{MutexGuard, PoisonError};
use std::sync::{Arc, Mutex};

use eframe::egui;
use eframe::glow::{self, HasContext};

pub use mpv::PlayerEvent;
use mpv::{Mpv, RenderContext};

type GetProcAddress = Arc<dyn Fn(&std::ffi::CStr) -> *const c_void + Send + Sync>;

/// Options tuned for live IPTV.
fn base_options(user_agent: &str) -> Vec<(String, String)> {
    [
        ("vo", "libmpv".into()),
        ("hwdec", "auto-safe".into()),
        ("terminal", "no".into()),
        ("input-default-bindings", "no".into()),
        ("osc", "no".into()),
        ("ytdl", "no".into()),
        ("load-scripts", "no".into()),
        ("idle", "yes".into()),
        ("keep-open", "no".into()),
        ("user-agent", user_agent.into()),
        ("network-timeout", "15".into()),
        ("cache", "yes".into()),
        ("cache-secs", "20".into()),
        ("demuxer-readahead-secs", "5".into()),
        ("demuxer-max-bytes", "64MiB".into()),
        // Reconnect dropped HTTP streams instead of stopping.
        ("stream-lavf-o", "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=5".into()),
        ("volume-max", "150".into()),
    ]
    .into_iter()
    .map(|(k, v): (&str, String)| (k.to_string(), v))
    .collect()
}

/// Commands for the player thread.
enum Cmd {
    Load { generation: u64, url: String, user_agent: String, referrer: String, headers: String },
    Stop,
    Set(&'static str, String),
    Command(Vec<String>),
    Quit,
}

/// Player status, updated by the player thread from mpv property changes.
#[derive(Debug, Clone, Default)]
pub struct PlayerState {
    pub paused: bool,
    pub buffering: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// The video player.
///
/// mpv's rule: the thread that renders (our GUI thread) must never call mpv
/// functions that wait on the mpv core, or the two can deadlock. So every
/// command and event goes through a separate player thread, and the GUI only
/// sends messages and reads a shared state snapshot.
pub struct Player {
    mpv: Arc<Mpv>,
    gl: Arc<Mutex<GlState>>,
    cmd_tx: Sender<Cmd>,
    events_rx: Receiver<(u64, PlayerEvent)>,
    generation: AtomicU64,
    state: Arc<Mutex<PlayerState>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct GlState {
    // Field order matters: `render` must drop before `mpv`.
    render: Option<RenderContext>,
    mpv: Arc<Mpv>,
    gpa: Box<GetProcAddress>,
    target: Option<Target>,
    error: Option<String>,
    repaint: *mut c_void,
}

// SAFETY: GlState is only used on the GL thread (paint callbacks,
// `destroy_gl`); the raw pointer is a leaked egui::Context, which is Sync.
unsafe impl Send for GlState {}

struct Target {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    w: i32,
    h: i32,
}

unsafe extern "C" fn get_proc_address(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    let f = unsafe { &*(ctx as *const GetProcAddress) };
    f(unsafe { std::ffi::CStr::from_ptr(name) }) as *mut c_void
}

unsafe extern "C" fn request_repaint(ctx: *mut c_void) {
    let ctx = unsafe { &*(ctx as *const egui::Context) };
    ctx.request_repaint();
}

impl Player {
    /// `gl_renderer` is the GL_RENDERER string; software renderers get
    /// lighter settings (their float framebuffers can come out black).
    pub fn new(
        egui_ctx: &egui::Context,
        get_proc: GetProcAddress,
        gl_renderer: &str,
        user_agent: &str,
        volume: f64,
        muted: bool,
    ) -> Result<Self, String> {
        let mut opts = base_options(user_agent);
        opts.push(("volume".into(), format!("{volume:.0}")));
        opts.push(("mute".into(), if muted { "yes" } else { "no" }.into()));
        if is_software_renderer(gl_renderer) {
            opts.push(("profile".into(), "fast".into()));
            opts.push(("fbo-format".into(), "rgba8".into()));
        }
        // Troubleshooting: IPTV_MPV_LOG=path writes mpv's log, and
        // IPTV_MPV_OPTS="key=value key2=value2" passes extra mpv options.
        if let Some(path) = std::env::var_os("IPTV_MPV_LOG") {
            opts.push(("log-file".into(), path.to_string_lossy().into_owned()));
        }
        if let Ok(extra) = std::env::var("IPTV_MPV_OPTS") {
            for kv in extra.split_whitespace() {
                if let Some((k, v)) = kv.split_once('=') {
                    opts.push((k.to_string(), v.to_string()));
                }
            }
        }
        let opts_ref: Vec<(&str, &str)> = opts.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let mpv = Arc::new(Mpv::new(&opts_ref)?);
        for prop in ["pause", "paused-for-cache", "video-params/w", "video-params/h"] {
            mpv.observe(prop)?;
        }

        // Leaked on purpose: mpv's render callback may fire until the very end.
        let repaint = Box::into_raw(Box::new(egui_ctx.clone())) as *mut c_void;
        let gl = GlState { mpv: mpv.clone(), gpa: Box::new(get_proc), render: None, target: None, error: None, repaint };

        let (cmd_tx, cmd_rx) = channel();
        // Bounded, so a minimized window can't pile up endless decoder warnings.
        let (ev_tx, events_rx) = sync_channel(512);
        let state = Arc::new(Mutex::new(PlayerState::default()));
        let thread = {
            let mpv = mpv.clone();
            let state = state.clone();
            let ctx = egui_ctx.clone();
            std::thread::Builder::new()
                .name("player".into())
                .spawn(move || player_thread(mpv, cmd_rx, ev_tx, state, ctx))
                .map_err(|e| e.to_string())?
        };

        let player = Self {
            mpv,
            gl: Arc::new(Mutex::new(gl)),
            cmd_tx,
            events_rx,
            generation: AtomicU64::new(0),
            state,
            thread: Some(thread),
        };
        // The renderer is created in the first paint callback, on the GL
        // thread; the app waits for `is_ready` before opening a stream.
        Ok(player)
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.cmd_tx.send(cmd);
        self.mpv.wakeup(); // safe from any thread; interrupts the player thread's wait
    }

    /// Open a stream, replacing the current one (the old connection closes
    /// first). Returns the load's generation: events carry it, so events
    /// from an earlier stream can be told apart.
    pub fn load(&self, url: &str, user_agent: &str, referrer: &str, headers: &[(String, String)]) -> u64 {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let headers = headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}").replace('\\', "\\\\").replace(',', "\\,"))
            .collect::<Vec<_>>()
            .join(",");
        self.send(Cmd::Load {
            generation,
            url: url.into(),
            user_agent: user_agent.into(),
            referrer: referrer.into(),
            headers,
        });
        generation
    }

    pub fn stop(&self) {
        self.send(Cmd::Stop);
    }

    pub fn set_volume(&self, volume: f64) {
        self.send(Cmd::Set("volume", format!("{volume:.0}")));
    }

    pub fn set_mute(&self, muted: bool) {
        self.send(Cmd::Set("mute", if muted { "yes" } else { "no" }.into()));
    }

    pub fn toggle_pause(&self) {
        self.send(Cmd::Command(vec!["cycle".into(), "pause".into()]));
    }

    /// Events since the last call, with the generation of the load they
    /// belong to (never blocks).
    pub fn events(&self) -> Vec<(u64, PlayerEvent)> {
        self.events_rx.try_iter().collect()
    }

    pub fn state(&self) -> PlayerState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// True once the video renderer exists (after the first paint).
    pub fn is_ready(&self) -> bool {
        lock(&self.gl).render.is_some()
    }

    pub fn render_error(&self) -> Option<String> {
        lock(&self.gl).error.clone()
    }

    /// Paint the video into `rect`.
    pub fn paint(&self, ui: &egui::Ui, rect: egui::Rect) {
        let gl_state = self.gl.clone();
        let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
            lock(&gl_state).paint(painter.gl(), &info);
        });
        ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });
    }

    /// Free GL resources. Call from `App::on_exit` with the GL context.
    pub fn destroy_gl(&self, gl: Option<&glow::Context>) {
        let mut st = lock(&self.gl);
        st.render = None;
        if let (Some(gl), Some(t)) = (gl, st.target.take()) {
            unsafe {
                gl.delete_framebuffer(t.fbo);
                gl.delete_texture(t.tex);
            }
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        lock(&self.gl).render = None; // the renderer must be freed before mpv
        self.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn player_thread(
    mpv: Arc<Mpv>,
    cmd_rx: Receiver<Cmd>,
    ev_tx: SyncSender<(u64, PlayerEvent)>,
    state: Arc<Mutex<PlayerState>>,
    ctx: egui::Context,
) {
    // Generation of the stream mpv is working on. After a Load, events still
    // queued from the previous stream are skipped until mpv starts the new one.
    let mut generation = 0u64;
    let mut waiting_for_start = false;
    let send = |generation: u64, ev: PlayerEvent| match ev_tx.try_send((generation, ev)) {
        Ok(()) | Err(TrySendError::Full(_)) => true,
        Err(TrySendError::Disconnected(_)) => false,
    };
    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            let result = match cmd {
                Cmd::Load { generation: g, url, user_agent, referrer, headers } => {
                    generation = g;
                    waiting_for_start = true;
                    let _ = mpv.set_property("user-agent", &user_agent);
                    let _ = mpv.set_property("referrer", &referrer);
                    let _ = mpv.set_property("http-header-fields", &headers);
                    let _ = mpv.set_property("pause", "no");
                    mpv.command(&["loadfile", &url, "replace"])
                }
                Cmd::Stop => mpv.command(&["stop"]),
                Cmd::Set(name, value) => mpv.set_property(name, &value),
                Cmd::Command(args) => {
                    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                    mpv.command(&refs)
                }
                Cmd::Quit => return,
            };
            if let Err(e) = result {
                send(generation, PlayerEvent::Log { level: "error".into(), text: e });
                ctx.request_repaint();
            }
        }
        let events = mpv.wait_events(0.25);
        let mut changed = false;
        for ev in events {
            match ev {
                PlayerEvent::Property { name, value } => {
                    if let Ok(mut s) = state.lock() {
                        let v = value.as_deref();
                        match name.as_str() {
                            "pause" => s.paused = v == Some("yes"),
                            "paused-for-cache" => s.buffering = v == Some("yes"),
                            "video-params/w" => s.width = v.and_then(|x| x.parse().ok()),
                            "video-params/h" => s.height = v.and_then(|x| x.parse().ok()),
                            _ => {}
                        }
                    }
                    changed = true;
                }
                PlayerEvent::Shutdown => return,
                PlayerEvent::StartFile if waiting_for_start => {
                    waiting_for_start = false;
                    send(generation, PlayerEvent::StartFile);
                    changed = true;
                }
                _ if waiting_for_start => {} // belongs to the previous stream
                other => {
                    if !send(generation, other) {
                        return;
                    }
                    changed = true;
                }
            }
        }
        if changed {
            ctx.request_repaint();
        }
    }
}

impl GlState {
    /// Create mpv's renderer if needed. Needs the GL context to be current.
    fn ensure_render_context(&mut self) -> bool {
        if self.render.is_some() {
            return true;
        }
        if self.error.is_some() {
            return false;
        }
        let gpa_ptr = &*self.gpa as *const GetProcAddress as *mut c_void;
        match unsafe { self.mpv.create_gl_render_context(get_proc_address, gpa_ptr) } {
            Ok(r) => {
                r.set_update_callback(request_repaint, self.repaint);
                self.render = Some(r);
                true
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    fn paint(&mut self, gl: &glow::Context, info: &egui::PaintCallbackInfo) {
        let vp = info.viewport_in_pixels();
        let (w, h) = (vp.width_px, vp.height_px);
        if w <= 0 || h <= 0 || self.error.is_some() {
            return;
        }
        if !self.ensure_render_context() {
            return;
        }
        unsafe {
            if self.target.as_ref().is_none_or(|t| t.w != w || t.h != h) {
                if let Some(t) = self.target.take() {
                    gl.delete_framebuffer(t.fbo);
                    gl.delete_texture(t.tex);
                }
                match create_target(gl, w, h) {
                    Ok(t) => self.target = Some(t),
                    Err(e) => {
                        self.error = Some(e);
                        return;
                    }
                }
            }
            let t = self.target.as_ref().unwrap();
            let prev_draw = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let prev_read = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            reset_gl_state(gl);

            let render = self.render.as_ref().unwrap();
            render.update();
            render.render(t.fbo.0.get() as i32, w, h, true);

            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(t.fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, prev_draw);
            gl.blit_framebuffer(
                0,
                0,
                w,
                h,
                vp.left_px,
                vp.from_bottom_px,
                vp.left_px + w,
                vp.from_bottom_px + h,
                glow::COLOR_BUFFER_BIT,
                glow::NEAREST,
            );
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, prev_read);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, prev_draw);
            render.report_swap();
        }
    }
}

/// Put the GL state mpv expects back to defaults: egui leaves its own
/// program, buffers, blending and scissor set, which can make mpv's output
/// come out black.
/// Lock, recovering from a poisoned mutex (a panic in a paint callback must
/// not stop the renderer from being freed before mpv).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_software_renderer(renderer: &str) -> bool {
    let r = renderer.to_ascii_lowercase();
    ["llvmpipe", "softpipe", "software", "basic render", "gdi generic", "swiftshader"].iter().any(|k| r.contains(k))
}

unsafe fn reset_gl_state(gl: &glow::Context) {
    unsafe {
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::STENCIL_TEST);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::FRAMEBUFFER_SRGB);
        gl.color_mask(true, true, true, true);
        gl.use_program(None);
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
        gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, None);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
    }
}

unsafe fn create_target(gl: &glow::Context, w: i32, h: i32) -> Result<Target, String> {
    unsafe {
        let tex = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w,
            h,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.bind_texture(glow::TEXTURE_2D, None);
        let fbo = gl.create_framebuffer()?;
        let prev = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        gl.bind_framebuffer(glow::FRAMEBUFFER, prev);
        if status != glow::FRAMEBUFFER_COMPLETE {
            gl.delete_framebuffer(fbo);
            gl.delete_texture(tex);
            return Err(format!("video framebuffer incomplete (0x{status:x})"));
        }
        Ok(Target { fbo, tex, w, h })
    }
}
