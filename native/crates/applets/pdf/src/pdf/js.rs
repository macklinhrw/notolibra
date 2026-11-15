//! The JavaScript engine the PDF.js model runs in.
//!
//! - **macOS: JavaScriptCore**, the system framework, through its C API. It
//!   loads the 2.2 MB worker in about 40 ms. With the `allow-jit`
//!   entitlement (the bundle signs the app with it) its JIT extracts a page's
//!   text about as fast as V8 (2.5–4.5 ms); without, its interpreter takes
//!   8–13 ms, still twice as fast as QuickJS.
//! - **Elsewhere: QuickJS** (`rquickjs`, already a dependency).
//!
//! Both run the same unmodified PDF.js and give identical items
//! (`model::tests`). `NOTOLIBRA_PDF_JS=quickjs` picks QuickJS on macOS too.
//! An engine lives on the thread that made it.

use super::assets;
use super::bytes::PdfBytes;
use std::sync::Arc;

const WORKER: &str = include_str!("../../assets/pdfjs/pdf.worker.mjs");
const PRELUDE: &str = include_str!("../../assets/pdfjs/prelude.js");
const DRIVER: &str = include_str!("../../assets/pdfjs/driver.js");

/// The worker as a classic script: its internals left on a global, and the
/// two Wasm image decoders' module lookups disabled (text never decodes
/// images).
fn worker_script() -> String {
    WORKER
        .replace("export { WorkerMessageHandler };", "globalThis.__pdfjsCore = { LocalPdfManager, WorkerTask, setVerbosityLevel };")
        .replace("import.meta.url", "\"\"")
        .replace("await import(", "await (async () => { throw new Error(\"no modules\"); })(")
}

/// A CMap or standard font PDF.js asks for (`FetchBinaryData`).
fn binary(kind: &str, name: &str) -> Option<&'static [u8]> {
    let table = if kind == "cMapUrl" { assets::CMAPS } else { assets::STANDARD_FONTS };
    table.iter().find(|(file, _)| *file == name).map(|(_, bytes)| *bytes)
}

/// A started engine with the document open.
pub trait Engine {
    /// Calls `notolibraPdf[name](arg)` and waits for its promise; the JSON
    /// string it resolves to.
    fn call(&mut self, name: &str, arg: Option<usize>) -> Result<String, String>;
    /// Which engine this is, for logs.
    fn name(&self) -> &'static str;
}

/// Loads PDF.js and opens `bytes`; returns the engine and `open`'s JSON
/// (`{ pages, labels }`).
pub fn start(bytes: Arc<PdfBytes>) -> Result<(Box<dyn Engine>, String), String> {
    #[cfg(target_os = "macos")]
    if std::env::var("NOTOLIBRA_PDF_JS").as_deref() != Ok("quickjs") {
        return jsc::Jsc::start(bytes).map(|(engine, opened)| (Box::new(engine) as Box<dyn Engine>, opened));
    }
    quickjs::QuickJs::start(bytes).map(|(engine, opened)| (Box::new(engine) as Box<dyn Engine>, opened))
}

mod quickjs {
    use super::*;
    use rquickjs::{ArrayBuffer, CatchResultExt, Context, Ctx, Function, Object, Promise, Runtime, TypedArray, Value};

    /// The shared bytes as an `ArrayBuffer` source JS can read but not write.
    struct Source(Arc<PdfBytes>);

    // SAFETY: the pointer is valid for `len` bytes until `Source` drops, and
    // `from_source_immutable` keeps JS from writing.
    unsafe impl rquickjs::ArrayBufferSource for Source {
        fn as_ptr(&self) -> *mut u8 {
            self.0.as_ptr() as *mut u8
        }
        fn len(&self) -> usize {
            self.0.len()
        }
    }

    pub struct QuickJs {
        _runtime: Runtime,
        context: Context,
    }

    fn host_binary<'js>(ctx: Ctx<'js>, kind: String, name: String) -> rquickjs::Result<Value<'js>> {
        match binary(&kind, &name) {
            Some(bytes) => Ok(TypedArray::<u8>::new(ctx, bytes.to_vec())?.into_value()),
            None => Ok(Value::new_null(ctx)),
        }
    }

    fn message(error: rquickjs::CaughtError) -> String {
        match error {
            rquickjs::CaughtError::Exception(exception) => {
                let name = exception.get::<_, String>("name").unwrap_or_default();
                let text = exception.message().unwrap_or_default();
                if name == "PasswordException" { format!("password: {text}") } else { text }
            }
            rquickjs::CaughtError::Value(value) => format!("{value:?}"),
            rquickjs::CaughtError::Error(error) => error.to_string(),
        }
    }

    fn call<'js, A: rquickjs::function::IntoArgs<'js>>(ctx: &Ctx<'js>, name: &str, args: A) -> Result<String, String> {
        let api: Object = ctx.globals().get("notolibraPdf").map_err(|e| e.to_string())?;
        let function: Function = api.get(name).map_err(|e| e.to_string())?;
        let promise: Promise = function.call(args).catch(ctx).map_err(message)?;
        promise.finish::<String>().catch(ctx).map_err(message)
    }

    impl QuickJs {
        pub fn start(bytes: Arc<PdfBytes>) -> Result<(QuickJs, String), String> {
            let runtime = Runtime::new().map_err(|e| e.to_string())?;
            runtime.set_memory_limit(2 << 30);
            runtime.set_max_stack_size(24 * 1024 * 1024);
            let context = Context::full(&runtime).map_err(|e| e.to_string())?;
            let opened = context.with(|ctx| -> Result<String, String> {
                let host = Object::new(ctx.clone()).map_err(|e| e.to_string())?;
                host.set("binary", Function::new(ctx.clone(), host_binary).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                ctx.globals().set("__host", host).map_err(|e| e.to_string())?;
                for (name, source) in [("prelude", PRELUDE.to_owned()), ("worker", worker_script()), ("driver", DRIVER.to_owned())] {
                    ctx.eval::<(), _>(source).catch(&ctx).map_err(|e| format!("{name}: {}", message(e)))?;
                }
                let buffer = ArrayBuffer::from_source_immutable(ctx.clone(), Source(bytes)).map_err(|e| e.to_string())?;
                let array = TypedArray::<u8>::from_arraybuffer(buffer).map_err(|e| e.to_string())?;
                call(&ctx, "open", (array,))
            })?;
            Ok((QuickJs { _runtime: runtime, context }, opened))
        }
    }

    impl Engine for QuickJs {
        fn call(&mut self, name: &str, arg: Option<usize>) -> Result<String, String> {
            self.context.with(|ctx| match arg {
                Some(arg) => call(&ctx, name, (arg,)),
                None => call(&ctx, name, ()),
            })
        }

        fn name(&self) -> &'static str {
            "QuickJS"
        }
    }
}

#[cfg(target_os = "macos")]
mod jsc {
    use super::*;
    use std::ffi::{CStr, CString, c_void};

    type Ctx = *const c_void;
    type Val = *const c_void;
    type Obj = *mut c_void;
    type Str = *mut c_void;
    type Callback = unsafe extern "C" fn(Ctx, Obj, Obj, usize, *const Val, *mut Val) -> Val;
    type Deallocator = unsafe extern "C" fn(*mut c_void, *mut c_void);

    /// `kJSTypedArrayTypeUint8Array`.
    const UINT8: u32 = 3;

    #[link(name = "JavaScriptCore", kind = "framework")]
    unsafe extern "C" {
        fn JSGlobalContextCreate(class: *const c_void) -> Ctx;
        fn JSGlobalContextRelease(ctx: Ctx);
        fn JSStringCreateWithUTF8CString(text: *const std::ffi::c_char) -> Str;
        fn JSStringRelease(string: Str);
        fn JSStringGetMaximumUTF8CStringSize(string: Str) -> usize;
        fn JSStringGetUTF8CString(string: Str, buffer: *mut std::ffi::c_char, size: usize) -> usize;
        fn JSEvaluateScript(ctx: Ctx, script: Str, this: Obj, url: Str, line: i32, exception: *mut Val) -> Val;
        fn JSContextGetGlobalObject(ctx: Ctx) -> Obj;
        fn JSObjectMake(ctx: Ctx, class: *const c_void, data: *mut c_void) -> Obj;
        fn JSObjectSetProperty(ctx: Ctx, object: Obj, name: Str, value: Val, attributes: u32, exception: *mut Val);
        fn JSObjectGetProperty(ctx: Ctx, object: Obj, name: Str, exception: *mut Val) -> Val;
        fn JSObjectMakeFunctionWithCallback(ctx: Ctx, name: Str, callback: Callback) -> Obj;
        fn JSObjectMakeTypedArrayWithBytesNoCopy(
            ctx: Ctx,
            kind: u32,
            bytes: *mut c_void,
            length: usize,
            deallocator: Option<Deallocator>,
            context: *mut c_void,
            exception: *mut Val,
        ) -> Obj;
        fn JSValueToStringCopy(ctx: Ctx, value: Val, exception: *mut Val) -> Str;
        fn JSValueIsUndefined(ctx: Ctx, value: Val) -> bool;
        fn JSValueMakeNull(ctx: Ctx) -> Val;
        fn JSValueMakeUndefined(ctx: Ctx) -> Val;
    }

    struct JsString(Str);

    impl JsString {
        fn new(text: &str) -> JsString {
            let text = CString::new(text.replace('\0', "")).unwrap_or_default();
            // SAFETY: a valid C string.
            JsString(unsafe { JSStringCreateWithUTF8CString(text.as_ptr()) })
        }
    }

    impl Drop for JsString {
        fn drop(&mut self) {
            // SAFETY: a string this wrapper created or copied.
            unsafe { JSStringRelease(self.0) };
        }
    }

    /// A JS value as a Rust string (`String(value)`).
    unsafe fn to_string(ctx: Ctx, value: Val) -> String {
        unsafe {
            let string = JsString(JSValueToStringCopy(ctx, value, std::ptr::null_mut()));
            if string.0.is_null() {
                return String::new();
            }
            let size = JSStringGetMaximumUTF8CStringSize(string.0);
            let mut buffer = vec![0 as std::ffi::c_char; size.max(1)];
            JSStringGetUTF8CString(string.0, buffer.as_mut_ptr(), size);
            CStr::from_ptr(buffer.as_ptr()).to_string_lossy().into_owned()
        }
    }

    unsafe extern "C" fn free_box(bytes: *mut c_void, context: *mut c_void) {
        let _ = bytes;
        // SAFETY: the `Box<[u8]>` leaked in `host_binary`.
        drop(unsafe { Box::from_raw(context.cast::<Vec<u8>>()) });
    }

    unsafe extern "C" fn free_arc(_bytes: *mut c_void, context: *mut c_void) {
        // SAFETY: the `Box<Arc<PdfBytes>>` leaked in `start`.
        drop(unsafe { Box::from_raw(context.cast::<Arc<PdfBytes>>()) });
    }

    /// `__host.binary(kind, filename)`.
    unsafe extern "C" fn host_binary(ctx: Ctx, _function: Obj, _this: Obj, count: usize, args: *const Val, _exception: *mut Val) -> Val {
        unsafe {
            if count < 2 {
                return JSValueMakeNull(ctx);
            }
            let (kind, name) = (to_string(ctx, *args), to_string(ctx, *args.add(1)));
            let Some(found) = binary(&kind, &name) else { return JSValueMakeNull(ctx) };
            let copy = Box::into_raw(Box::new(found.to_vec()));
            let array = JSObjectMakeTypedArrayWithBytesNoCopy(
                ctx,
                UINT8,
                (*copy).as_mut_ptr().cast(),
                (*copy).len(),
                Some(free_box),
                copy.cast(),
                std::ptr::null_mut(),
            );
            if array.is_null() {
                drop(Box::from_raw(copy));
                return JSValueMakeNull(ctx);
            }
            array as Val
        }
    }

    pub struct Jsc {
        ctx: Ctx,
    }

    impl Drop for Jsc {
        fn drop(&mut self) {
            // SAFETY: the context this engine created.
            unsafe { JSGlobalContextRelease(self.ctx) };
        }
    }

    impl Jsc {
        fn eval(&self, code: &str) -> Result<Val, String> {
            let script = JsString::new(code);
            let mut exception: Val = std::ptr::null();
            // SAFETY: a live context and string.
            let value = unsafe { JSEvaluateScript(self.ctx, script.0, std::ptr::null_mut(), std::ptr::null_mut(), 1, &mut exception) };
            if !exception.is_null() {
                // SAFETY: as above.
                return Err(unsafe { to_string(self.ctx, exception) });
            }
            Ok(value)
        }

        fn global(&self, name: &str) -> Val {
            let key = JsString::new(name);
            // SAFETY: a live context.
            unsafe { JSObjectGetProperty(self.ctx, JSContextGetGlobalObject(self.ctx), key.0, std::ptr::null_mut()) }
        }

        fn set_global(&self, name: &str, value: Val) {
            let key = JsString::new(name);
            // SAFETY: a live context and value.
            unsafe { JSObjectSetProperty(self.ctx, JSContextGetGlobalObject(self.ctx), key.0, value, 0, std::ptr::null_mut()) };
        }

        /// Runs `expression` and waits for its promise. JavaScriptCore drains
        /// the microtask queue when the evaluation returns, and every await
        /// in the driver settles within it (no I/O, timers are microtasks).
        fn settle(&self, expression: &str) -> Result<String, String> {
            self.eval(&format!(
                "globalThis.__out = undefined; globalThis.__err = undefined; Promise.resolve().then(() => {expression}).then(v => {{ globalThis.__out = v; }}, e => {{ globalThis.__err = (e && e.name === 'PasswordException' ? 'password: ' : '') + String(e && e.message || e); }});"
            ))?;
            let out = self.global("__out");
            // SAFETY: a live context and value.
            unsafe {
                if !JSValueIsUndefined(self.ctx, out) {
                    return Ok(to_string(self.ctx, out));
                }
                let error = self.global("__err");
                if !JSValueIsUndefined(self.ctx, error) {
                    return Err(to_string(self.ctx, error));
                }
            }
            Err("PDF.js didn't finish".into())
        }

        pub fn start(bytes: Arc<PdfBytes>) -> Result<(Jsc, String), String> {
            // SAFETY: a new context, released by `Drop`.
            let ctx = unsafe { JSGlobalContextCreate(std::ptr::null()) };
            if ctx.is_null() {
                return Err("JavaScriptCore didn't start".into());
            }
            let engine = Jsc { ctx };
            // SAFETY: a live context; the callback matches JSC's signature.
            unsafe {
                let host = JSObjectMake(ctx, std::ptr::null(), std::ptr::null_mut());
                let name = JsString::new("binary");
                let function = JSObjectMakeFunctionWithCallback(ctx, name.0, host_binary);
                JSObjectSetProperty(ctx, host, name.0, function as Val, 0, std::ptr::null_mut());
                engine.set_global("__host", host as Val);
            }
            for (name, source) in [("prelude", PRELUDE.to_owned()), ("worker", worker_script()), ("driver", DRIVER.to_owned())] {
                engine.eval(&source).map_err(|e| format!("{name}: {e}"))?;
            }
            // The rasterizer's bytes without a copy; PDF.js only reads them.
            let (ptr, len) = (bytes.as_ptr() as *mut c_void, bytes.len());
            let keep = Box::into_raw(Box::new(bytes));
            // SAFETY: `len` bytes at `ptr`, alive until `free_arc` drops `keep`.
            let array =
                unsafe { JSObjectMakeTypedArrayWithBytesNoCopy(ctx, UINT8, ptr, len, Some(free_arc), keep.cast(), std::ptr::null_mut()) };
            if array.is_null() {
                // SAFETY: not handed to JSC.
                drop(unsafe { Box::from_raw(keep) });
                return Err("JavaScriptCore couldn't take the PDF".into());
            }
            engine.set_global("__bytes", array as Val);
            let opened = engine.settle("notolibraPdf.open(__bytes)");
            // SAFETY: a live context.
            engine.set_global("__bytes", unsafe { JSValueMakeUndefined(ctx) });
            Ok((engine, opened?))
        }
    }

    impl Engine for Jsc {
        fn call(&mut self, name: &str, arg: Option<usize>) -> Result<String, String> {
            match arg {
                Some(arg) => self.settle(&format!("notolibraPdf.{name}({arg})")),
                None => self.settle(&format!("notolibraPdf.{name}()")),
            }
        }

        fn name(&self) -> &'static str {
            "JavaScriptCore"
        }
    }
}
