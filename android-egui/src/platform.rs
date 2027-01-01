//! The Android host (Kotlin `EguiActivity`) and Rust talking over JNI. On the desktop the
//! values keep their defaults and nothing is called.
//!
//! In: safe-area insets, native text field events. Out: native text fields (create, move,
//! style, set text, remove), Termux control, clipboard. Kotlin side:
//! `android/app/src/native/java/io/github/chlebqowy/naron/EguiActivity.kt` (+ `Termux.kt` in `src/main`).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, Ordering};

#[cfg(target_os = "android")]
static FONT_SCALE: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(1.0_f32.to_bits());
#[cfg(target_os = "android")]
static FONT_WEIGHT_ADJUSTMENT: AtomicI32 = AtomicI32::new(0);

/// Naron Testing is a separate app: its own Termux folders, ports and commands.
pub fn is_testing() -> bool {
    instance().is_some()
}

/// The port of this app's same-device bridge listener (Naron Testing has its own).
pub fn local_port() -> u16 {
    if is_testing() { 8797 } else { 8787 }
}

/// What the app calls itself.
pub fn app_name() -> &'static str {
    if is_testing() { "Naron Testing" } else { "Naron" }
}

/// The one Naron and Naron Testing leave to each other.
pub fn sibling_port() -> u16 {
    if is_testing() { 8787 } else { 8797 }
}

/// The Termux command that starts this app's bridge (`termux-setup.sh` links it into `$PREFIX/bin`).
pub fn start_command() -> &'static str {
    if is_testing() { "naron-testing-start-bridge" } else { "naron-start-bridge" }
}

/// The Android text scale, independent of the density used for control sizes.
pub fn font_scale() -> f32 {
    #[cfg(target_os = "android")]
    {
        f32::from_bits(FONT_SCALE.load(Ordering::Relaxed))
    }
    #[cfg(not(target_os = "android"))]
    {
        1.0
    }
}

/// Android's accessibility font weight change, expressed in typeface weight units.
pub fn font_weight_adjustment() -> i32 {
    #[cfg(target_os = "android")]
    {
        FONT_WEIGHT_ADJUSTMENT.load(Ordering::Relaxed)
    }
    #[cfg(not(target_os = "android"))]
    {
        0
    }
}

/// Safe-area insets (left, top, right, bottom) in physical pixels for bars and cutouts. GameActivity always draws edge-to-edge.
static IME_BOTTOM: AtomicI32 = AtomicI32::new(0);
static HARDWARE_KEYBOARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static HARDWARE_NOTICED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static FOREGROUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

static REDUCED_MOTION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The phone's animations are switched off: nothing should move that doesn't report progress.
pub fn reduced_motion() -> bool {
    REDUCED_MOTION.load(Ordering::Relaxed)
}

pub fn is_foreground() -> bool {
    FOREGROUND.load(Ordering::Relaxed)
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn set_foreground(foreground: bool) {
    FOREGROUND.store(foreground, Ordering::Relaxed);
    if !foreground {
        crate::voice::left();
    }
}

pub fn hardware_keyboard() -> bool {
    HARDWARE_KEYBOARD.load(Ordering::Relaxed)
}

/// True once when a physical keyboard is connected.
pub fn take_keyboard_connected() -> bool {
    HARDWARE_KEYBOARD.load(Ordering::Relaxed) && !HARDWARE_NOTICED.swap(true, Ordering::Relaxed)
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn set_hardware_keyboard(connected: bool) {
    if !connected {
        HARDWARE_NOTICED.store(false, Ordering::Relaxed);
    }
    HARDWARE_KEYBOARD.store(connected, Ordering::Relaxed);
    wake();
}
static INSETS: [AtomicI32; 4] = [
    AtomicI32::new(0),
    AtomicI32::new(0),
    AtomicI32::new(0),
    AtomicI32::new(0),
];
/// To wake the UI when something arrives from Kotlin (nothing may be animating: Fast mode).
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// A file on this phone that another app wants in Naron, by its real path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalOpen {
    Edit(String),
    /// A Linux program, for the Shell tab.
    Program(String),
}

static EXTERNAL_OPEN: std::sync::Mutex<Option<ExternalOpen>> = std::sync::Mutex::new(None);

/// The file another app last sent, once.
pub fn take_external_open() -> Option<ExternalOpen> {
    EXTERNAL_OPEN.lock().ok()?.take()
}

/// A document opened from another Android app (`ACTION_VIEW` / `ACTION_EDIT` / `ACTION_SEND`).
#[derive(Debug, Clone)]
pub struct DeviceFile {
    pub uri: String,
    pub name: String,
    pub bytes: Vec<u8>,
    pub writable: bool,
    pub error: String,
}

static DEVICE_OPEN: std::sync::Mutex<Option<DeviceFile>> = std::sync::Mutex::new(None);

/// The Android device document another app last sent to Naron, once.
pub fn take_device_file() -> Option<DeviceFile> {
    DEVICE_OPEN.lock().ok()?.take()
}

static SHARED_PROMPT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Text shared from another Android app to put into the chat composer, once.
pub fn take_shared_prompt() -> Option<String> {
    SHARED_PROMPT.lock().ok()?.take()
}

#[cfg(test)]
pub(crate) fn set_shared_prompt_for_test(text: String) {
    if let Ok(mut pending) = SHARED_PROMPT.lock() {
        *pending = Some(text);
    }
}

/// Termux's answer to a command run with [`termux_query`]: the command's own output and exit code,
/// and Termux's error code (`err`, 0 when it ran it; without `allow-external-apps` it refuses).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TermuxAnswer {
    pub exit: i32,
    pub err: i32,
    pub errmsg: String,
    pub stdout: String,
    pub stderr: String,
}

impl TermuxAnswer {
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn from_json(json: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_owned();
        let num = |k: &str| v.get(k).and_then(|x| x.as_i64()).unwrap_or(-1) as i32;
        Some(Self { exit: num("exit"), err: num("err"), errmsg: text("errmsg"), stdout: text("stdout"), stderr: text("stderr") })
    }
}

/// What the QR scanner returned: the text, or why there is none ("denied", "blocked", "no_camera", "failed", "cancelled").
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scan {
    Text(String),
    Failed(String),
}

static SCANNED: std::sync::Mutex<Option<Scan>> = std::sync::Mutex::new(None);

/// The scanner's result since the last call, once.
pub fn take_scan() -> Option<Scan> {
    SCANNED.lock().ok()?.take()
}

static PICKED_IMAGES: std::sync::Mutex<Vec<(String, Vec<u8>)>> = std::sync::Mutex::new(Vec::new());

/// The images chosen since the last call: name and file content.
pub fn take_picked_images() -> Vec<(String, Vec<u8>)> {
    PICKED_IMAGES.lock().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default()
}

/// Called once the egui context exists.
pub fn attach(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
}

fn wake() {
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// (left, top, right, bottom) in physical pixels.
pub fn insets_px() -> [f32; 4] {
    INSETS.each_ref().map(|a| a.load(Ordering::Relaxed) as f32)
}

pub fn ime_bottom_px() -> f32 {
    IME_BOTTOM.load(Ordering::Relaxed) as f32
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))] // only the JNI export (and tests) call it
fn set_insets(v: [i32; 4]) {
    for (a, v) in INSETS.iter().zip(v) {
        a.store(v.max(0), Ordering::Relaxed);
    }
    wake();
}

/// Where the app keeps its settings: the app's internal files dir on Android, the user's
/// config dir on the desktop (`NARON_NATIVE_DATA` overrides both; legacy `ORBIT_NATIVE_DATA`
/// is also honoured). `None` = don't persist.
pub fn data_dir() -> Option<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("NARON_NATIVE_DATA").or_else(|| std::env::var_os("ORBIT_NATIVE_DATA")) {
        return Some(dir.into());
    }
    #[cfg(target_os = "android")]
    {
        android::internal_data_path()
    }
    #[cfg(not(target_os = "android"))]
    {
        use std::path::PathBuf;

        #[cfg(windows)]
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("AppData/Roaming")))?;
        #[cfg(target_os = "macos")]
        let base = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
        #[cfg(not(any(windows, target_os = "macos")))]
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        let target = base.join("naron-native");
        #[cfg(not(windows))]
        {
            let mut legacy_dirs = vec![base.join("orbit-native")];
            if let Some(home) = std::env::var_os("HOME") {
                legacy_dirs.push(PathBuf::from(&home).join(".config/naron-native"));
                legacy_dirs.push(PathBuf::from(home).join(".config/orbit-native"));
            }
            for legacy in legacy_dirs {
                if legacy != target && legacy.is_dir() {
                    if !target.exists() {
                        let result = std::fs::create_dir_all(&base)
                            .and_then(|()| std::fs::rename(&legacy, &target));
                        if let Err(error) = result {
                            eprintln!("Could not move Naron settings: {error}");
                            if !target.exists() {
                                return Some(legacy);
                            }
                        } else {
                            break;
                        }
                    } else {
                        eprintln!("Naron settings also exist at {}", legacy.display());
                    }
                }
            }
        }
        #[cfg(windows)]
        {
            let legacy = base.join("orbit-native");
            if legacy != target && legacy.is_dir() && !target.exists() {
                let _ = std::fs::create_dir_all(&base).and_then(|()| std::fs::rename(&legacy, &target));
            }
        }
        Some(target)
    }
}

/// Termux control, the clipboard: Kotlin on Android; on the desktop there's no Termux and
/// egui's own clipboard is used.
#[cfg(not(target_os = "android"))]
mod desktop {
    pub fn start_termux_bridge(_restart: bool) -> bool {
        false
    }
    pub fn bootstrap_termux() -> bool {
        false
    }
    pub fn open_termux() -> bool {
        false
    }
    pub fn is_termux_installed() -> bool {
        false
    }
    pub fn termux_query(_id: u32, _script: &str) -> bool {
        false
    }
    pub fn take_termux_result(_id: u32) -> Option<super::TermuxAnswer> {
        None
    }
    pub fn open_termux_settings() -> bool {
        false
    }
    pub fn open_developer_options() -> bool {
        false
    }
    pub fn has_termux_permission() -> bool {
        false
    }
    pub fn request_termux_permission(_at_launch: bool) -> bool {
        false
    }
    /// Whether this platform can start a bridge itself (Termux).
    pub fn can_start_termux() -> bool {
        false
    }
    pub fn set_launcher_icon(_icon_id: &str) -> bool {
        false
    }
    pub fn launcher_icon() -> String {
        String::new()
    }
    pub fn can_change_launcher_icon() -> bool {
        false
    }
    pub fn supports_notifications() -> bool {
        false
    }
    pub fn has_notification_permission() -> bool {
        true
    }
    pub fn request_notification_permission() {}
    pub fn open_notification_settings() -> bool {
        false
    }
    pub fn show_notification(_id: i32, _title: &str, _body: &str, _session: &str) {}
    pub fn start_drive_mode() -> bool {
        false
    }
    pub fn copy_to_clipboard(ctx: &egui::Context, text: &str) {
        ctx.copy_text(text.to_owned());
    }
    pub fn open_url(ctx: &egui::Context, url: &str) {
        ctx.open_url(egui::OpenUrl::new_tab(url));
    }
    pub fn open_remote_file(_url: &str, _file_name: &str, _token: &str, _fingerprint: &str) -> bool {
        false
    }
    pub fn write_device_file(uri: &str, bytes: &[u8]) -> Result<(), String> {
        let Some(path) = uri.strip_prefix("file://") else {
            return Err("Saving Android document URIs requires Android".into());
        };
        std::fs::write(path, bytes).map_err(|e| format!("Could not save file: {e}"))
    }
    pub fn read_device_file(uri: &str) -> Result<Vec<u8>, String> {
        let Some(path) = uri.strip_prefix("file://") else {
            return Err("Reading Android document URIs requires Android".into());
        };
        std::fs::read(path).map_err(|e| format!("Could not read file: {e}"))
    }
    pub fn pick_images() -> bool {
        false
    }
    pub fn scan_qr() -> bool {
        false
    }
    /// The desktop build shows the button too (a failed start explains itself); it has no camera scanner.
    pub fn can_scan_qr() -> bool {
        true
    }
    pub fn open_app_settings() -> bool {
        false
    }
    pub fn can_listen() -> bool {
        false
    }
    pub fn start_listening(_record: bool) -> bool {
        false
    }
    pub fn speech_languages() {}
    pub fn set_speech_language(_tag: &str, _install: bool) {}
    pub fn play_sound(_pcm: &[u8], _rate: u32) {}
    pub fn stop_listening(_keep: bool) {}
    pub fn speak(_text: &str) {}
    pub fn silence() {}
    pub fn hide_keyboard() -> bool {
        false
    }
    pub fn set_immersive(_on: bool) {}
    pub fn move_task_to_back() {}
    /// No native text overlay on the desktop: egui's own selection is used.
    pub fn has_text_overlay() -> bool {
        false
    }
    pub fn update_text_overlay(_spec: &crate::native_text_overlay::OverlaySpec) {}
    pub fn remove_text_overlay() {}
    pub fn app_build_tag() -> Option<String> {
        None
    }
    /// `NARON_INSTANCE=testing` shows what Naron Testing looks like.
    pub fn instance() -> Option<String> {
        std::env::var("NARON_INSTANCE").ok().filter(|i| !i.is_empty())
    }
    pub fn bundled_bridge_json() -> Option<String> {
        None
    }
    pub fn encrypt_secret(plain: &str) -> Option<String> {
        Some(plain.to_owned())
    }
    pub fn decrypt_secret(value: &str) -> String {
        value.to_owned()
    }
}
#[cfg(not(target_os = "android"))]
pub use desktop::*;

#[cfg(target_os = "android")]
pub use android::*;

#[cfg(target_os = "android")]
mod android {
    use super::{FONT_SCALE, FONT_WEIGHT_ADJUSTMENT, IME_BOTTOM, set_insets, wake};
    use crate::text_field::{FieldEvents, FieldHost, CodeState, FieldSpec};
    use jni::JNIEnv;
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::sys::{jboolean, jint};
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use winit::platform::android::activity::AndroidApp;

    static ANDROID_APP: OnceLock<AndroidApp> = OnceLock::new();

    /// Called from `android_main` before eframe starts.
    pub fn set_android_app(app: &AndroidApp) {
        let _ = ANDROID_APP.set(app.clone());
    }

    /// Runs `f` with a JNI env and the running activity. The activity comes from
    /// `AndroidApp::activity_as_ptr` (ndk-context's context is the `Application`). A Java
    /// exception is described and cleared: left pending, the next JNI call aborts the process.
    fn with_activity<T>(what: &str, f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>) -> Option<T> {
        let Some(app) = ANDROID_APP.get() else {
            // Started by the car, without a window: its service has the few methods needed then.
            let service = CAR_SERVICE.lock().ok()?.clone()?;
            return with_object(&service.0, what, &service.1, f);
        };
        // Safety: android-activity initialised ndk-context with the process VM; the activity
        // pointer is a global reference android-activity holds while the activity lives.
        let vm = unsafe { jni::JavaVM::from_raw(ndk_context::android_context().vm().cast()) }.ok()?;
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        with_object(&vm, what, &activity, f)
    }

    fn with_object<T>(vm: &jni::JavaVM, what: &str, object: &JObject, f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>) -> Option<T> {
        let run = || -> jni::errors::Result<T> {
            let mut env = vm.attach_current_thread()?;
            let result = f(&mut env, object);
            if env.exception_check()? {
                env.exception_describe()?;
                env.exception_clear()?;
            }
            result
        };
        run().map_err(|e| log::warn!("{what}: {e}")).ok()
    }

    /// `CarService` while a hands-free conversation runs, and the app's files folder.
    type Service = std::sync::Arc<(jni::JavaVM, jni::objects::GlobalRef, std::path::PathBuf)>;
    static CAR_SERVICE: Mutex<Option<Service>> = Mutex::new(None);

    struct CarHost(Service);

    impl CarHost {
        fn call(&self, name: &str) {
            with_object(&self.0.0, name, &self.0.1, |env, service| env.call_method(service, name, "()V", &[]).map(drop));
        }
    }

    impl crate::voice::car::Host for CarHost {
        fn speak(&self, text: &str) {
            with_object(&self.0.0, "say", &self.0.1, |env, service| {
                let text = env.new_string(text)?;
                env.call_method(service, "say", "(Ljava/lang/String;)V", &[JValue::Object(&text)]).map(drop)
            });
        }
        fn silence(&self) {
            self.call("hush");
        }
        fn listen(&self) {
            self.call("hear");
        }
        fn stop_listening(&self) {
            self.call("stopHearing");
        }
        fn active(&self, on: bool) {
            with_object(&self.0.0, "conversation", &self.0.1, |env, service| {
                env.call_method(service, "conversation", "(Z)V", &[JValue::Bool(on.into())]).map(drop)
            });
        }
        fn start_bridge(&self) {
            start_termux_bridge(false);
        }
        fn show(&self, view: &str) {
            with_object(&self.0.0, "show", &self.0.1, |env, service| {
                let view = env.new_string(view)?;
                env.call_method(service, "show", "(Ljava/lang/String;)V", &[JValue::Object(&view)]).map(drop)
            });
        }
    }

    impl Drop for CarHost {
        fn drop(&mut self) {
            self.call("ended");
            if let Ok(mut service) = CAR_SERVICE.lock()
                && service.as_ref().is_some_and(|s| std::sync::Arc::ptr_eq(s, &self.0))
            {
                *service = None;
            }
        }
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_HandsFree_nativeButton(mut env: JNIEnv, service: JObject, button: jint, text: JString, data_dir: JString) {
        use crate::voice::car::{Button, press};
        let text = env.get_string(&text).map(String::from).unwrap_or_default();
        let Ok(dir) = env.get_string(&data_dir).map(|d| std::path::PathBuf::from(String::from(d))) else { return };
        let Some(button) = Button::from_native(button, text) else { return };
        press(button, || {
            let host = std::sync::Arc::new((env.get_java_vm().ok()?, env.new_global_ref(&service).ok()?, dir.clone()));
            *CAR_SERVICE.lock().ok()? = Some(host.clone());
            Some((Box::new(CarHost(host)) as Box<dyn crate::voice::car::Host>, crate::settings::Settings::load(&dir)))
        });
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_MessageReceiver_nativeReply(mut env: JNIEnv, _class: JClass, session: JString, text: JString) -> jboolean {
        let session = env.get_string(&session).map(String::from).unwrap_or_default();
        let text = env.get_string(&text).map(String::from).unwrap_or_default();
        crate::notify::reply(&session, &text).into()
    }

    /// Hands-free from here on, also in the background (asks for the microphone the first time).
    pub fn start_drive_mode() -> bool {
        call_bool("startDriveMode", "()Z", &[])
    }

    pub(super) fn internal_data_path() -> Option<std::path::PathBuf> {
        match ANDROID_APP.get() {
            Some(app) => app.internal_data_path(),
            None => CAR_SERVICE.lock().ok()?.as_ref().map(|s| s.2.clone()),
        }
    }

    /// A no-argument (or simple) `EguiActivity` method returning `boolean`.
    /// A Termux start: `restart` (if the method takes it), then the token the bridge must require.
    fn call_with_phone_token(name: &str, sig: &str, restart: Option<bool>) -> bool {
        let token = super::PHONE_TOKEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        with_activity(name, |env, activity| {
            let token = env.new_string(&token)?;
            let token = JValue::Object(&token);
            let args = match restart {
                Some(restart) => vec![JValue::Bool(restart.into()), token],
                None => vec![token],
            };
            env.call_method(activity, name, sig, &args)?.z()
        })
        .unwrap_or(false)
    }

    fn call_bool(name: &str, sig: &str, args: &[JValue]) -> bool {
        with_activity(name, |env, activity| env.call_method(activity, name, sig, args)?.z()).unwrap_or(false)
    }

    /// A no-argument `EguiActivity` method returning a Java `String`.
    fn call_string(name: &str) -> Option<String> {
        with_activity(name, |env, activity| {
            let obj = env.call_method(activity, name, "()Ljava/lang/String;", &[])?.l()?;
            if obj.is_null() {
                return Ok(String::new());
            }
            let s: String = env.get_string(&JString::from(obj))?.into();
            Ok(s)
        })
        .filter(|s| !s.is_empty())
    }

    pub fn app_build_tag() -> Option<String> {
        call_string("getAppBuildTag")
    }

    /// `testing` in Naron Testing.
    pub fn instance() -> Option<String> {
        call_string("getInstance")
    }

    pub fn bundled_bridge_json() -> Option<String> {
        call_string("getBundledBridgeJson")
    }

    fn call_string_transform(name: &str, input: &str) -> Option<String> {
        with_activity(name, |env, activity| {
            let arg = env.new_string(input)?;
            let obj = env.call_method(
                activity,
                name,
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&arg)],
            )?.l()?;
            if obj.is_null() {
                return Ok(String::new());
            }
            let s: String = env.get_string(&JString::from(obj))?.into();
            Ok(s)
        })
    }

    /// `None` if the key store failed; never write the secret in the clear instead.
    pub fn encrypt_secret(plain: &str) -> Option<String> {
        if plain.is_empty() {
            return Some(String::new());
        }
        call_string_transform("encryptSecret", plain).filter(|s| !s.is_empty())
    }

    pub fn decrypt_secret(value: &str) -> String {
        if value.is_empty() {
            return String::new();
        }
        call_string_transform("decryptSecret", value).unwrap_or_else(|| value.to_owned())
    }

    /// Starts (or restarts) the Termux bridge through RUN_COMMAND. False if it couldn't be sent.
    pub fn start_termux_bridge(restart: bool) -> bool {
        call_with_phone_token("startTermuxBridge", "(ZLjava/lang/String;)Z", Some(restart))
    }

    /// First-time Termux setup with the bundled bridge; opens Termux.
    pub fn bootstrap_termux() -> bool {
        call_with_phone_token("bootstrapTermux", "(Ljava/lang/String;)Z", None)
    }

    /// Asks for the RUN_COMMAND permission. `at_launch`: the automatic request, which a recreated
    /// activity skips. False if there was nothing to ask (Termux missing, or already granted).
    pub fn request_termux_permission(at_launch: bool) -> bool {
        call_bool("requestTermuxPermission", "(Z)Z", &[JValue::Bool(at_launch.into())])
    }

    pub fn open_termux() -> bool {
        call_bool("openTermux", "()Z", &[])
    }

    /// Whether the Termux app is installed.
    pub fn is_termux_installed() -> bool {
        call_bool("isTermuxInstalled", "()Z", &[])
    }

    /// Runs `script` in a background Termux session; the answer comes back as [`take_termux_result`].
    pub fn termux_query(id: u32, script: &str) -> bool {
        with_activity("runTermuxQuery", |env, activity| {
            let arg = env.new_string(script)?;
            env.call_method(activity, "runTermuxQuery", "(ILjava/lang/String;)Z", &[JValue::Int(id as i32), JValue::Object(&arg)])?.z()
        })
        .unwrap_or(false)
    }

    /// Termux's answer to [`termux_query`] `id`, once.
    pub fn take_termux_result(id: u32) -> Option<super::TermuxAnswer> {
        let json = with_activity("takeTermuxResult", |env, activity| {
            let obj = env.call_method(activity, "takeTermuxResult", "(I)Ljava/lang/String;", &[JValue::Int(id as i32)])?.l()?;
            if obj.is_null() {
                return Ok(String::new());
            }
            let s: String = env.get_string(&JString::from(obj))?.into();
            Ok(s)
        })?;
        super::TermuxAnswer::from_json(&json)
    }

    /// Android's app page for Termux (battery usage, background activity).
    pub fn open_termux_settings() -> bool {
        call_bool("openTermuxSettings", "()Z", &[])
    }

    pub fn open_developer_options() -> bool {
        call_bool("openDeveloperOptions", "()Z", &[])
    }

    pub fn has_termux_permission() -> bool {
        call_bool("hasTermuxPermission", "()Z", &[])
    }

    pub fn can_start_termux() -> bool {
        true
    }

    pub fn can_change_launcher_icon() -> bool {
        true
    }

    pub fn supports_notifications() -> bool {
        true
    }

    pub fn has_notification_permission() -> bool {
        call_bool("hasNotificationPermission", "()Z", &[])
    }

    pub fn request_notification_permission() {
        with_activity("requestNotificationPermission", |env, activity| {
            env.call_method(activity, "requestNotificationPermission", "()V", &[])?;
            Ok(())
        });
    }

    pub fn open_notification_settings() -> bool {
        call_bool("openNotificationSettings", "()Z", &[])
    }

    pub fn show_notification(id: i32, title: &str, body: &str, session: &str) {
        with_activity("showNotification", |env, activity| {
            let title = env.new_string(title)?;
            let body = env.new_string(body)?;
            let session = env.new_string(session)?;
            env.call_method(
                activity,
                "showNotification",
                "(ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Int(id), JValue::Object(&title), JValue::Object(&body), JValue::Object(&session)],
            )?;
            Ok(())
        });
    }

    /// The id of the launcher icon shown now, or "".
    pub fn launcher_icon() -> String {
        call_string("launcherIcon").unwrap_or_default()
    }

    /// Restarts the app under another launcher icon.
    pub fn set_launcher_icon(icon_id: &str) -> bool {
        with_activity("setLauncherIcon", |env, activity| {
            let id = env.new_string(icon_id)?;
            env.call_method(activity, "setLauncherIcon", "(Ljava/lang/String;)Z", &[JValue::Object(&id)])?.z()
        })
        .unwrap_or(false)
    }

    pub fn copy_to_clipboard(_ctx: &egui::Context, text: &str) {
        with_activity("copyToClipboard", |env, activity| {
            let text = env.new_string(text)?;
            env.call_method(activity, "copyToClipboard", "(Ljava/lang/String;)V", &[JValue::Object(&text)])?;
            Ok(())
        });
    }

    pub fn open_url(_ctx: &egui::Context, url: &str) {
        with_activity("openUrl", |env, activity| {
            let url = env.new_string(url)?;
            env.call_method(activity, "openUrl", "(Ljava/lang/String;)Z", &[JValue::Object(&url)])?;
            Ok(())
        });
    }

    pub fn open_remote_file(url: &str, file_name: &str, token: &str, fingerprint: &str) -> bool {
        with_activity("openRemoteFile", |env, activity| {
            let url = env.new_string(url)?;
            let name = env.new_string(file_name)?;
            let mime = env.new_string("")?;
            let token = env.new_string(token)?;
            let fingerprint = env.new_string(fingerprint)?;
            env.call_method(
                activity,
                "openRemoteFile",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",
                &[JValue::Object(&url), JValue::Object(&name), JValue::Object(&mime), JValue::Object(&token), JValue::Object(&fingerprint)],
            )?
            .z()
        })
        .unwrap_or(false)
    }

    pub fn write_device_file(uri: &str, bytes: &[u8]) -> Result<(), String> {
        let result = with_activity("writeDeviceFile", |env, activity| {
            let uri = env.new_string(uri)?;
            let data = env.byte_array_from_slice(bytes)?;
            let obj = env.call_method(
                activity,
                "writeDeviceFile",
                "(Ljava/lang/String;[B)Ljava/lang/String;",
                &[JValue::Object(&uri), JValue::Object(&data)],
            )?.l()?;
            if obj.is_null() {
                return Ok(String::new());
            }
            let s: String = env.get_string(&JString::from(obj))?.into();
            Ok(s)
        });
        match result {
            Some(err) if err.is_empty() => Ok(()),
            Some(err) => Err(err),
            None => Err("Could not save file".into()),
        }
    }

    pub fn read_device_file(uri: &str) -> Result<Vec<u8>, String> {
        with_activity("readDeviceFile", |env, activity| {
            let uri = env.new_string(uri)?;
            let obj = env.call_method(
                activity,
                "readDeviceFile",
                "(Ljava/lang/String;)[B",
                &[JValue::Object(&uri)],
            )?.l()?;
            if obj.is_null() {
                return Ok(None);
            }
            Ok(Some(env.convert_byte_array(jni::objects::JByteArray::from(obj))?))
        })
        .flatten()
        .ok_or_else(|| "Could not reload file".into())
    }

    pub fn pick_images() -> bool {
        call_bool("pickImages", "()Z", &[])
    }

    pub fn can_scan_qr() -> bool {
        true
    }

    /// Opens the camera scanner; the answer arrives as [`take_scan`].
    pub fn scan_qr() -> bool {
        call_bool("scanQr", "()Z", &[])
    }

    /// Android's page for Naron (permissions).
    pub fn open_app_settings() -> bool {
        call_bool("openAppSettings", "()Z", &[])
    }

    pub fn can_listen() -> bool {
        call_bool("canListen", "()Z", &[])
    }

    /// Opens the microphone (Android asks the first time); `voice::Event`s follow. `record`: only
    /// for its sound, which goes to `voice::push_sound`.
    pub fn start_listening(record: bool) -> bool {
        call_bool("startListening", "(Z)Z", &[JValue::Bool(record.into())])
    }

    /// Asks for `voice::Event::Languages`.
    pub fn speech_languages() {
        with_activity("speechLanguages", |env, activity| {
            env.call_method(activity, "speechLanguages", "()V", &[])?;
            Ok(())
        });
    }

    /// The language the phone listens for, empty: the phone's own. `install`: fetch it now if it is
    /// missing, not only when it is first needed.
    pub fn set_speech_language(tag: &str, install: bool) {
        with_activity("setSpeechLanguage", |env, activity| {
            let tag = env.new_string(tag)?;
            env.call_method(activity, "setSpeechLanguage", "(Ljava/lang/String;Z)V", &[JValue::Object(&tag), JValue::Bool(install.into())])?;
            Ok(())
        });
    }

    /// Plays 16-bit mono sound after what is already queued.
    pub fn play_sound(pcm: &[u8], rate: u32) {
        with_activity("playSound", |env, activity| {
            let pcm = env.byte_array_from_slice(pcm)?;
            env.call_method(activity, "playSound", "([BI)V", &[JValue::Object(&pcm), JValue::Int(rate as i32)])?;
            Ok(())
        });
    }

    /// Closes it: with the text so far, or dropping it.
    pub fn stop_listening(keep: bool) {
        with_activity("stopListening", |env, activity| {
            env.call_method(activity, "stopListening", "(Z)V", &[JValue::Bool(keep.into())])?;
            Ok(())
        });
    }

    /// Says `text` after what is already queued.
    pub fn speak(text: &str) {
        with_activity("speak", |env, activity| {
            let text = env.new_string(text)?;
            env.call_method(activity, "speak", "(Ljava/lang/String;)V", &[JValue::Object(&text)])?;
            Ok(())
        });
    }

    pub fn silence() {
        with_activity("silence", |env, activity| {
            env.call_method(activity, "silence", "()V", &[])?;
            Ok(())
        });
    }

    pub fn hide_keyboard() -> bool {
        call_bool("hideSoftKeyboard", "()Z", &[])
    }

    /// Hides the system bars, or shows them again.
    pub fn set_immersive(on: bool) {
        call_bool("hideSystemBars", "(Z)Z", &[JValue::Bool(on.into())]);
    }

    pub fn move_task_to_back() {
        with_activity("moveAppToBack", |env, activity| {
            env.call_method(activity, "moveAppToBack", "()V", &[])?;
            Ok(())
        });
    }

    pub fn has_text_overlay() -> bool {
        call_bool("hasTextOverlay", "()Z", &[])
    }

    /// The native `TextView` over conversation text (`native_text_overlay.rs`, font parity).
    pub fn update_text_overlay(s: &crate::native_text_overlay::OverlaySpec) {
        with_activity("updateTextOverlay", |env, activity| {
            let text = env.new_string(&s.text)?;
            let runs = env.new_int_array(s.runs.len() as i32)?;
            env.set_int_array_region(&runs, 0, &s.runs)?;
            let [left, top, width] = s.rect;
            let ints = [left, top, width, s.visible_y[0], s.visible_y[1], s.press[0], s.press[1]];
            let mut args: Vec<JValue> = ints.into_iter().map(JValue::Int).collect();
            args.extend([
                JValue::Object(&text),
                JValue::Object(&runs),
                JValue::Int(s.line_height),
                JValue::Int(s.accent),
                JValue::Bool(s.system_font.into()),
            ]);
            env.call_method(activity, "updateTextOverlay", "(IIIIIIILjava/lang/String;[IIIZ)V", &args)?;
            Ok(())
        });
    }

    pub fn remove_text_overlay() {
        with_activity("removeTextOverlay", |env, activity| {
            env.call_method(activity, "removeTextOverlay", "()V", &[])?;
            Ok(())
        });
    }

    /// Events from the native fields, collected until the UI reads them.
    static INBOX: Mutex<Option<HashMap<i32, FieldEvents>>> = Mutex::new(None);

    fn with_inbox(key: jint, f: impl FnOnce(&mut FieldEvents)) {
        if let Ok(mut inbox) = INBOX.lock() {
            f(inbox.get_or_insert_with(HashMap::new).entry(key).or_default());
        }
        wake();
    }

    /// [`FieldHost`] backed by `EguiActivity`'s `EditText` overlay.
    pub struct NativeFields;

    impl FieldHost for NativeFields {
        fn update(&self, key: i32, s: &FieldSpec) {
            with_activity("updateField", |env, activity| {
                let hint = env.new_string(&s.hint)?;
                let [l, t, w, h] = s.rect;
                let args = [
                    JValue::Int(key),
                    JValue::Int(l),
                    JValue::Int(t),
                    JValue::Int(w),
                    JValue::Int(h),
                    JValue::Int(s.visible_y[0]),
                    JValue::Int(s.visible_y[1]),
                    JValue::Bool(s.multiline.into()),
                    JValue::Object(&hint),
                    JValue::Float(s.text_size_px),
                    JValue::Int(s.text_colour),
                    JValue::Int(s.hint_colour),
                    JValue::Int(s.accent),
                    JValue::Int(s.kind as i32),
                    JValue::Bool(s.system_font.into()),
                    JValue::Int(s.gutter_colour),
                    JValue::Float(s.gutter_radius_px),
                    JValue::Bool(s.wrap.into()),
                ];
                env.call_method(activity, "updateField", "(IIIIIIIZLjava/lang/String;FIIIIZIFZ)V", &args)?;
                Ok(())
            });
        }
        fn set_code(&self, key: i32, code: &CodeState) {
            with_activity("setFieldCode", |env, activity| {
                let marks = env.byte_array_from_slice(&code.marks)?;
                let [added, modified, deleted] = code.mark_colours;
                let args = [
                    JValue::Int(key),
                    JValue::Object(&marks),
                    JValue::Int(added),
                    JValue::Int(modified),
                    JValue::Int(deleted),
                    JValue::Bool(code.auto_indent.into()),
                ];
                env.call_method(activity, "setFieldCode", "(I[BIIIZ)V", &args)?;
                Ok(())
            });
        }
        fn set_spans(&self, key: i32, text: &str, runs: &[i32]) {
            with_activity("setFieldSpans", |env, activity| {
                let text = env.new_string(text)?;
                let array = env.new_int_array(runs.len() as i32)?;
                env.set_int_array_region(&array, 0, runs)?;
                let args = [JValue::Int(key), JValue::Object(&text), JValue::Object(&array)];
                env.call_method(activity, "setFieldSpans", "(ILjava/lang/String;[I)V", &args)?;
                Ok(())
            });
        }
        fn reveal(&self, key: i32, line: usize, column: usize) {
            with_activity("revealLine", |env, activity| {
                let args = [JValue::Int(key), JValue::Int(line as i32), JValue::Int(column as i32)];
                env.call_method(activity, "revealLine", "(III)V", &args)?;
                Ok(())
            });
        }
        fn set_text(&self, key: i32, text: &str) {
            with_activity("setFieldText", |env, activity| {
                let text = env.new_string(text)?;
                env.call_method(activity, "setFieldText", "(ILjava/lang/String;)V", &[JValue::Int(key), JValue::Object(&text)])?;
                Ok(())
            });
        }
        fn focus(&self, key: i32) {
            with_activity("focusField", |env, activity| {
                env.call_method(activity, "focusField", "(I)V", &[JValue::Int(key)])?;
                Ok(())
            });
        }
        fn remove(&self, key: i32) {
            with_activity("removeField", |env, activity| {
                env.call_method(activity, "removeField", "(I)V", &[JValue::Int(key)])?;
                Ok(())
            });
        }
        fn take_events(&self, key: i32) -> FieldEvents {
            INBOX.lock().ok().and_then(|mut inbox| inbox.as_mut()?.remove(&key)).unwrap_or_default()
        }
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeKey(mut env: JNIEnv, _class: JClass, code: jint, meta: jint, text: JString, in_field: jboolean) -> jboolean {
        let text: String = env.get_string(&text).map(Into::into).unwrap_or_default();
        let taken = crate::keyboard::offer(code, meta, text, in_field != 0);
        if taken && let Some(ctx) = super::CTX.get() {
            ctx.request_repaint();
        }
        jboolean::from(taken)
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeOnHardwareKeyboard(
        _env: JNIEnv,
        _class: JClass,
        connected: jboolean,
    ) {
        super::set_hardware_keyboard(connected != 0);
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeOnForeground(
        _env: JNIEnv,
        _class: JClass,
        foreground: jboolean,
    ) {
        super::set_foreground(foreground != 0);
        wake();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeOnReducedMotion(_env: JNIEnv, _class: JClass, reduced: jboolean) {
        super::REDUCED_MOTION.store(reduced != 0, std::sync::atomic::Ordering::Relaxed);
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeFieldText(
        mut env: JNIEnv,
        _class: JClass,
        key: jint,
        text: JString,
    ) {
        let text: String = match env.get_string(&text) {
            Ok(s) => s.into(),
            Err(e) => return log::warn!("nativeFieldText: {e}"),
        };
        with_inbox(key, |ev| ev.text = Some(text));
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeFieldFocus(_env: JNIEnv, _class: JClass, key: jint, focused: jboolean) {
        with_inbox(key, |ev| ev.focused = Some(focused != 0));
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeFieldHeights(_env: JNIEnv, _class: JClass, key: jint, layout: jint, line: jint) {
        with_inbox(key, |ev| ev.heights = Some((layout, line)));
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeFieldSubmit(_env: JNIEnv, _class: JClass, key: jint) {
        with_inbox(key, |ev| ev.submitted = true);
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeFieldCursorLines(_env: JNIEnv, _class: JClass, key: jint, first: jint, last: jint) {
        with_inbox(key, |ev| ev.cursor_lines = Some((first.max(1) as usize, last.max(first).max(1) as usize)));
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeFieldZoom(_env: JNIEnv, _class: JClass, key: jint, factor: jni::sys::jfloat) {
        with_inbox(key, |ev| ev.zoom = Some(ev.zoom.unwrap_or(1.0) * factor));
    }

    /// `EguiActivity.nativeOnInsets` reports system bars separately from the keyboard.
    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeOnInsets(_env: JNIEnv, _class: JClass, left: jint, top: jint, right: jint, bottom: jint, ime_bottom: jint) {
        IME_BOTTOM.store(ime_bottom.max(0), std::sync::atomic::Ordering::Relaxed);
        set_insets([left, top, right, bottom]);
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeImagePicked(mut env: JNIEnv, _class: JClass, name: JString, bytes: jni::objects::JByteArray) {
        let Ok(name) = env.get_string(&name).map(String::from) else { return };
        let Ok(bytes) = env.convert_byte_array(&bytes) else { return };
        if let Ok(mut picked) = super::PICKED_IMAGES.lock() {
            picked.push((name, bytes));
        }
        super::wake();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeQrScanned(mut env: JNIEnv, _class: JClass, text: JString, error: JString) {
        let text = env.get_string(&text).map(String::from).unwrap_or_default();
        let error = env.get_string(&error).map(String::from).unwrap_or_default();
        if let Ok(mut scanned) = super::SCANNED.lock() {
            *scanned = Some(if text.is_empty() { super::Scan::Failed(if error.is_empty() { "failed".into() } else { error }) } else { super::Scan::Text(text) });
        }
        super::wake();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeMicrophoneRefused(_env: JNIEnv, _class: JClass) {
        crate::voice::push_event(crate::voice::Event::ListenFailed("Allow the microphone for Naron in Android’s settings".into()));
        super::wake();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_Voice_nativeVoice(mut env: JNIEnv, _class: JClass, kind: jint, text: JString, level: jni::sys::jfloat) {
        let text = env.get_string(&text).map(String::from).unwrap_or_default();
        if let Some(event) = crate::voice::Event::from_native(kind, text, level) {
            crate::voice::push_event(event);
            super::wake();
        }
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_Voice_nativeSound(env: JNIEnv, _class: JClass, pcm: jni::objects::JByteArray) {
        if let Ok(pcm) = env.convert_byte_array(pcm) {
            crate::voice::push_sound(&pcm);
            super::wake();
        }
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeOpenFile(
        mut env: JNIEnv,
        _class: JClass,
        path: jni::objects::JString,
        program: jboolean,
    ) {
        let Ok(path) = env.get_string(&path).map(String::from) else { return };
        if let Ok(mut pending) = super::EXTERNAL_OPEN.lock() {
            *pending = Some(if program != 0 { super::ExternalOpen::Program(path) } else { super::ExternalOpen::Edit(path) });
        }
        super::wake();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeOpenDeviceFile(
        mut env: JNIEnv,
        _class: JClass,
        uri: JString,
        name: JString,
        bytes: jni::objects::JByteArray,
        writable: jboolean,
        error: JString,
    ) {
        let Ok(uri) = env.get_string(&uri).map(String::from) else { return };
        let name = env.get_string(&name).map(String::from).unwrap_or_else(|_| "file.txt".into());
        let bytes = env.convert_byte_array(&bytes).unwrap_or_default();
        let error = env.get_string(&error).map(String::from).unwrap_or_default();
        if let Ok(mut pending) = super::DEVICE_OPEN.lock() {
            *pending = Some(super::DeviceFile { uri, name, bytes, writable: writable != 0, error });
        }
        super::wake();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeSharePrompt(
        mut env: JNIEnv,
        _class: JClass,
        text: JString,
    ) {
        let Ok(text) = env.get_string(&text).map(String::from) else { return };
        if let Ok(mut pending) = super::SHARED_PROMPT.lock() {
            *pending = Some(text);
        }
        super::wake();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_chlebqowy_naron_EguiActivity_nativeOnTypography(_env: JNIEnv, _class: JClass, scale: jni::sys::jfloat, weight_adjustment: jint) {
        FONT_WEIGHT_ADJUSTMENT.store(weight_adjustment.clamp(-300, 600), std::sync::atomic::Ordering::Relaxed);
        if scale.is_finite() && scale > 0.0 {
            FONT_SCALE.store(scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
            wake();
        }
    }
}

/// A key the key store couldn't encrypt was left out of a save since the last check.
static KEY_STORE_FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// [`encrypt_secret`] for writing to disk: empty, and noted for the user, when the key store fails.
pub(crate) fn seal_secret(plain: &str) -> String {
    encrypt_secret(plain).unwrap_or_else(|| {
        KEY_STORE_FAILED.store(true, Ordering::Relaxed);
        String::new()
    })
}

pub(crate) fn take_key_store_failure() -> bool {
    KEY_STORE_FAILED.swap(false, Ordering::Relaxed)
}

/// The bridge token of this phone's own Termux, handed to Termux with every start.
static PHONE_TOKEN: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn set_phone_token(token: &str) {
    token.trim().clone_into(&mut PHONE_TOKEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insets_round_trip_and_clamp() {
        set_insets([0, 96, 0, -5]);
        assert_eq!(insets_px(), [0.0, 96.0, 0.0, 0.0]);
        set_insets([0; 4]);
    }
}
