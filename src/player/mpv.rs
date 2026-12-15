//! Minimal libmpv binding, loaded at run time.
//!
//! Loading the DLL dynamically means building the app needs no mpv SDK:
//! the portable folder just ships `libmpv-2.dll` next to the .exe.

use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::sync::Arc;

use libloading::Library;

#[repr(C)]
pub struct MpvHandle {
    _p: [u8; 0],
}
#[repr(C)]
pub struct MpvRenderContext {
    _p: [u8; 0],
}

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
    playlist_insert_id: i64,
    playlist_insert_num_entries: c_int,
}

#[repr(C)]
struct MpvEventLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

const FORMAT_STRING: c_int = 1;
const EVENT_PROPERTY_CHANGE: c_int = 22;

#[repr(C)]
pub struct RenderParam {
    pub kind: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct OpenGlInitParams {
    pub get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct OpenGlFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

pub const RENDER_PARAM_INVALID: c_int = 0;
pub const RENDER_PARAM_API_TYPE: c_int = 1;
pub const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const RENDER_PARAM_FLIP_Y: c_int = 4;
pub const RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;

const EVENT_SHUTDOWN: c_int = 1;
const EVENT_LOG_MESSAGE: c_int = 2;
const EVENT_START_FILE: c_int = 6;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_PLAYBACK_RESTART: c_int = 21;

const END_FILE_REASON_EOF: c_int = 0;
const END_FILE_REASON_ERROR: c_int = 4;

type Callback = unsafe extern "C" fn(*mut c_void);

/// Function table resolved from the DLL.
struct Api {
    _lib: Library,
    create: unsafe extern "C" fn() -> *mut MpvHandle,
    initialize: unsafe extern "C" fn(*mut MpvHandle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(*mut MpvHandle),
    set_option_string: unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(*mut MpvHandle, *mut *const c_char) -> c_int,
    wait_event: unsafe extern "C" fn(*mut MpvHandle, c_double) -> *mut MpvEvent,
    wakeup: unsafe extern "C" fn(*mut MpvHandle),
    observe_property: unsafe extern "C" fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int,
    request_log_messages: unsafe extern "C" fn(*mut MpvHandle, *const c_char) -> c_int,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    render_create: unsafe extern "C" fn(*mut *mut MpvRenderContext, *mut MpvHandle, *mut RenderParam) -> c_int,
    render_set_update_callback: unsafe extern "C" fn(*mut MpvRenderContext, Option<Callback>, *mut c_void),
    render_update: unsafe extern "C" fn(*mut MpvRenderContext) -> u64,
    render_render: unsafe extern "C" fn(*mut MpvRenderContext, *mut RenderParam) -> c_int,
    render_report_swap: unsafe extern "C" fn(*mut MpvRenderContext),
    render_free: unsafe extern "C" fn(*mut MpvRenderContext),
}

fn library_candidates() -> Vec<std::path::PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["libmpv-2.dll", "mpv-2.dll"]
    } else if cfg!(target_os = "macos") {
        &["libmpv.2.dylib", "libmpv.dylib"]
    } else {
        &["libmpv.so.2", "libmpv.so"]
    };
    let mut out = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())) {
        out.extend(names.iter().map(|n| dir.join(n)));
        // macOS app bundle: IPTVPlayer.app/Contents/{MacOS,Frameworks}
        if cfg!(target_os = "macos") {
            out.extend(names.iter().map(|n| dir.join("../Frameworks").join(n)));
        }
    }
    // Homebrew (Apple Silicon, then Intel) for running from a source build.
    if cfg!(target_os = "macos") {
        for prefix in ["/opt/homebrew/lib", "/usr/local/lib"] {
            out.extend(names.iter().map(|n| std::path::Path::new(prefix).join(n)));
        }
    }
    // On Windows only the copy next to the program is used, never one found
    // via the current directory or PATH.
    if !cfg!(windows) {
        out.extend(names.iter().map(std::path::PathBuf::from));
    }
    out
}

/// Load a library; on Windows its own dependencies are looked up only in
/// its folder and the system folders.
unsafe fn open_library(path: &std::path::Path) -> Result<Library, libloading::Error> {
    #[cfg(windows)]
    {
        use libloading::os::windows as w;
        unsafe { w::Library::load_with_flags(path, w::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | w::LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) }
            .map(Into::into)
    }
    #[cfg(not(windows))]
    unsafe {
        Library::new(path)
    }
}

impl Api {
    fn load() -> Result<Self, String> {
        let mut last_err = String::new();
        for path in library_candidates() {
            // SAFETY: loading libmpv runs its initializers, which have no
            // preconditions.
            match unsafe { open_library(&path) } {
                Ok(lib) => return unsafe { Self::resolve(lib) }.map_err(|e| format!("{}: {e}", path.display())),
                Err(e) if path.is_absolute() && path.exists() => {
                    // Include the OS reason (libloading's message alone says only "failed").
                    let e = match std::error::Error::source(&e) {
                        Some(src) => format!("{e}: {src}"),
                        None => e.to_string(),
                    };
                    if e.contains("os error 193") {
                        return Err(format!(
                            "{} is damaged or not the 64-bit version ({e}). Copy it again from the portable folder.",
                            path.display()
                        ));
                    }
                    if !cfg!(windows) {
                        return Err(format!("{} is present but could not be loaded ({e}).", path.display()));
                    }
                    // The DLL is there but one of its own dependencies is not.
                    return Err(format!(
                        "{} is present but could not be loaded ({e}). It needs vulkan-1.dll, which comes \
                         with your graphics driver: updating the GPU driver usually fixes this.",
                        path.display()
                    ));
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        Err(if cfg!(target_os = "macos") {
            format!("libmpv was not found. Use the IPTVPlayer.app download, or install it with \"brew install mpv\". ({last_err})")
        } else {
            format!(
                "libmpv was not found. Put {} next to the program. ({last_err})",
                if cfg!(windows) { "libmpv-2.dll" } else { "libmpv.so.2" }
            )
        })
    }

    unsafe fn resolve(lib: Library) -> Result<Self, libloading::Error> {
        macro_rules! sym {
            ($name:literal) => {
                // SAFETY: the signatures above match mpv's client.h/render.h.
                *unsafe { lib.get(concat!($name, "\0").as_bytes()) }?
            };
        }
        Ok(Self {
            create: sym!("mpv_create"),
            initialize: sym!("mpv_initialize"),
            terminate_destroy: sym!("mpv_terminate_destroy"),
            set_option_string: sym!("mpv_set_option_string"),
            set_property_string: sym!("mpv_set_property_string"),
            command: sym!("mpv_command"),
            wait_event: sym!("mpv_wait_event"),
            wakeup: sym!("mpv_wakeup"),
            observe_property: sym!("mpv_observe_property"),
            request_log_messages: sym!("mpv_request_log_messages"),
            error_string: sym!("mpv_error_string"),
            render_create: sym!("mpv_render_context_create"),
            render_set_update_callback: sym!("mpv_render_context_set_update_callback"),
            render_update: sym!("mpv_render_context_update"),
            render_render: sym!("mpv_render_context_render"),
            render_report_swap: sym!("mpv_render_context_report_swap"),
            render_free: sym!("mpv_render_context_free"),
            _lib: lib,
        })
    }
}

/// What happened in the player since the last poll.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    StartFile,
    FileLoaded,
    PlaybackRestart,
    /// Playback ended. `error` is set when it ended because of a failure.
    EndFile { error: Option<String>, eof: bool },
    /// A warning or error line from mpv (useful to show why a stream failed).
    Log { level: String, text: String },
    /// An observed property changed; `None` when it is unavailable.
    Property { name: String, value: Option<String> },
    Shutdown,
}

/// An mpv player instance.
pub struct Mpv {
    api: Arc<Api>,
    handle: *mut MpvHandle,
}

// SAFETY: the mpv client API is thread-safe for a handle.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

impl Mpv {
    /// Create and initialize a player. `options` are set before init.
    pub fn new(options: &[(&str, &str)]) -> Result<Self, String> {
        let api = Arc::new(Api::load()?);
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err("mpv_create failed".into());
        }
        let mpv = Mpv { api, handle };
        for (k, v) in options {
            mpv.set_option(k, v)?;
        }
        let rc = unsafe { (mpv.api.initialize)(mpv.handle) };
        if rc < 0 {
            return Err(format!("mpv_initialize failed: {}", mpv.error_string(rc)));
        }
        let level = CString::new("warn").unwrap();
        unsafe { (mpv.api.request_log_messages)(mpv.handle, level.as_ptr()) };
        Ok(mpv)
    }

    fn error_string(&self, code: c_int) -> String {
        unsafe { CStr::from_ptr((self.api.error_string)(code)) }.to_string_lossy().into_owned()
    }

    fn check(&self, rc: c_int, what: &str) -> Result<(), String> {
        if rc < 0 { Err(format!("{what}: {}", self.error_string(rc))) } else { Ok(()) }
    }

    pub fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        let (n, v) = (cstr(name), cstr(value));
        let rc = unsafe { (self.api.set_option_string)(self.handle, n.as_ptr(), v.as_ptr()) };
        self.check(rc, &format!("option {name}"))
    }

    pub fn set_property(&self, name: &str, value: &str) -> Result<(), String> {
        let (n, v) = (cstr(name), cstr(value));
        let rc = unsafe { (self.api.set_property_string)(self.handle, n.as_ptr(), v.as_ptr()) };
        self.check(rc, &format!("property {name}"))
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = unsafe { (self.api.command)(self.handle, ptrs.as_mut_ptr()) };
        self.check(rc, args.first().copied().unwrap_or("command"))
    }

    /// Interrupt a `wait_events` call in another thread.
    pub fn wakeup(&self) {
        unsafe { (self.api.wakeup)(self.handle) };
    }

    /// Get `Property` events whenever `name` changes.
    pub fn observe(&self, name: &str) -> Result<(), String> {
        let n = cstr(name);
        let rc = unsafe { (self.api.observe_property)(self.handle, 0, n.as_ptr(), FORMAT_STRING) };
        self.check(rc, &format!("observe {name}"))
    }

    /// Wait up to `timeout` seconds for events, then drain all pending ones.
    /// Never call this from the render (GUI) thread.
    pub fn wait_events(&self, timeout: f64) -> Vec<PlayerEvent> {
        let mut out = Vec::new();
        let mut wait = timeout;
        loop {
            let ev = unsafe { &*(self.api.wait_event)(self.handle, wait) };
            wait = 0.0;
            match ev.event_id {
                0 => break,
                EVENT_SHUTDOWN => {
                    out.push(PlayerEvent::Shutdown);
                    break;
                }
                EVENT_START_FILE => out.push(PlayerEvent::StartFile),
                EVENT_FILE_LOADED => out.push(PlayerEvent::FileLoaded),
                EVENT_PLAYBACK_RESTART => out.push(PlayerEvent::PlaybackRestart),
                EVENT_END_FILE if !ev.data.is_null() => {
                    let ef = unsafe { &*(ev.data as *const MpvEventEndFile) };
                    let error = (ef.reason == END_FILE_REASON_ERROR).then(|| self.error_string(ef.error));
                    out.push(PlayerEvent::EndFile { error, eof: ef.reason == END_FILE_REASON_EOF });
                }
                EVENT_PROPERTY_CHANGE if !ev.data.is_null() => {
                    let p = unsafe { &*(ev.data as *const MpvEventProperty) };
                    let name = unsafe { CStr::from_ptr(p.name) }.to_string_lossy().into_owned();
                    let value = (p.format == FORMAT_STRING && !p.data.is_null())
                        .then(|| unsafe { *(p.data as *const *const c_char) })
                        .filter(|s| !s.is_null())
                        .map(|s| unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned());
                    out.push(PlayerEvent::Property { name, value });
                }
                EVENT_LOG_MESSAGE if !ev.data.is_null() => {
                    let m = unsafe { &*(ev.data as *const MpvEventLogMessage) };
                    let s = |p: *const c_char| {
                        if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().trim().to_string() }
                    };
                    out.push(PlayerEvent::Log { level: s(m.level), text: format!("{}: {}", s(m.prefix), s(m.text)) });
                }
                _ => {}
            }
        }
        out
    }

    /// Create the OpenGL render context. Must be called with the GL context current.
    ///
    /// # Safety
    /// `gpa_ctx` must stay valid until the returned context is freed.
    pub unsafe fn create_gl_render_context(
        &self,
        get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
        gpa_ctx: *mut c_void,
    ) -> Result<RenderContext, String> {
        let api_type = cstr("opengl");
        let mut init = OpenGlInitParams { get_proc_address, get_proc_address_ctx: gpa_ctx };
        let mut params = [
            RenderParam { kind: RENDER_PARAM_API_TYPE, data: api_type.as_ptr() as *mut c_void },
            RenderParam { kind: RENDER_PARAM_OPENGL_INIT_PARAMS, data: &mut init as *mut _ as *mut c_void },
            RenderParam { kind: RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
        ];
        let mut ctx = std::ptr::null_mut();
        let rc = unsafe { (self.api.render_create)(&mut ctx, self.handle, params.as_mut_ptr()) };
        self.check(rc, "render context")?;
        Ok(RenderContext { api: self.api.clone(), ctx })
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        unsafe { (self.api.terminate_destroy)(self.handle) };
    }
}

/// mpv's OpenGL renderer. Free it (drop) before the `Mpv` it came from,
/// with the GL context current.
pub struct RenderContext {
    api: Arc<Api>,
    ctx: *mut MpvRenderContext,
}

unsafe impl Send for RenderContext {}

impl RenderContext {
    /// `cb` runs on an mpv thread when a new frame is ready. `data` must
    /// outlive this context.
    pub fn set_update_callback(&self, cb: Callback, data: *mut c_void) {
        unsafe { (self.api.render_set_update_callback)(self.ctx, Some(cb), data) };
    }

    pub fn update(&self) -> u64 {
        unsafe { (self.api.render_update)(self.ctx) }
    }

    /// Draw the current frame into framebuffer `fbo` of size `w`x`h`.
    pub fn render(&self, fbo: i32, w: i32, h: i32, flip_y: bool) {
        let mut target = OpenGlFbo { fbo, w, h, internal_format: 0 };
        let mut flip: c_int = flip_y as c_int;
        let mut block: c_int = 0;
        let mut params = [
            RenderParam { kind: RENDER_PARAM_OPENGL_FBO, data: &mut target as *mut _ as *mut c_void },
            RenderParam { kind: RENDER_PARAM_FLIP_Y, data: &mut flip as *mut _ as *mut c_void },
            RenderParam { kind: RENDER_PARAM_BLOCK_FOR_TARGET_TIME, data: &mut block as *mut _ as *mut c_void },
            RenderParam { kind: RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
        ];
        unsafe { (self.api.render_render)(self.ctx, params.as_mut_ptr()) };
    }

    pub fn report_swap(&self) {
        unsafe { (self.api.render_report_swap)(self.ctx) };
    }
}

impl Drop for RenderContext {
    fn drop(&mut self) {
        unsafe { (self.api.render_free)(self.ctx) };
    }
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}
