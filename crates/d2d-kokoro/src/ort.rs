//! A minimal binding to the ONNX Runtime C API, loaded with `dlopen` at run time.
//!
//! Why hand-written: the `ort` crate with `load-dynamic` adds ~300 KB to a size-optimised binary (it drags in
//! ndarray, a typed session/tensor API and error machinery); this file needs a dozen function pointers out of
//! the `OrtApi` table. The library is never linked: it is the shared object `ensure_runtime` fetched, opened by
//! absolute path, so a machine without Kokoro pays nothing.
//!
//! The table indices below come from `include/onnxruntime_c_api.h` of the pinned release (`struct OrtApi`, in
//! declaration order). They are stable across versions (ORT only appends), but `ORT_API_VERSION` is requested
//! explicitly so an older library refuses instead of reading a shorter table.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;

use d2d_types::{Result, err};

/// `ORT_API_VERSION` of the pinned release (1.21).
const API_VERSION: u32 = 21;

#[cfg_attr(target_os = "linux", link(name = "dl"))]
unsafe extern "C" {
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

const RTLD_NOW: c_int = 2;

type Status = *mut c_void;
type Ptr = *mut c_void;

#[repr(C)]
struct ApiBase {
    get_api: unsafe extern "C" fn(u32) -> *const *const c_void,
}

/// Indices into `OrtApi` (see module docs).
mod idx {
    pub const GET_ERROR_MESSAGE: usize = 2;
    pub const CREATE_ENV: usize = 3;
    pub const CREATE_SESSION: usize = 7;
    pub const RUN: usize = 9;
    pub const CREATE_SESSION_OPTIONS: usize = 10;
    pub const CREATE_TENSOR_WITH_DATA: usize = 49;
    pub const GET_TENSOR_MUTABLE_DATA: usize = 51;
    pub const GET_TENSOR_ELEMENT_COUNT: usize = 64;
    pub const GET_TENSOR_TYPE_AND_SHAPE: usize = 65;
    pub const CREATE_CPU_MEMORY_INFO: usize = 69;
    pub const RELEASE_ENV: usize = 92;
    pub const RELEASE_STATUS: usize = 93;
    pub const RELEASE_MEMORY_INFO: usize = 94;
    pub const RELEASE_SESSION: usize = 95;
    pub const RELEASE_VALUE: usize = 96;
    pub const RELEASE_TENSOR_TYPE_AND_SHAPE: usize = 99;
    pub const RELEASE_SESSION_OPTIONS: usize = 100;
}

const ELEMENT_FLOAT: c_int = 1;
const ELEMENT_INT64: c_int = 7;
const LOG_WARNING: c_int = 2;
const ARENA_ALLOCATOR: c_int = 1;
const MEM_TYPE_DEFAULT: c_int = 0;

type FnGetErrorMessage = unsafe extern "C" fn(Status) -> *const c_char;
type FnCreateEnv = unsafe extern "C" fn(c_int, *const c_char, *mut Ptr) -> Status;
type FnCreateSession = unsafe extern "C" fn(Ptr, *const c_char, Ptr, *mut Ptr) -> Status;
type FnRun = unsafe extern "C" fn(Ptr, Ptr, *const *const c_char, *const Ptr, usize, *const *const c_char, usize, *mut Ptr) -> Status;
type FnCreateSessionOptions = unsafe extern "C" fn(*mut Ptr) -> Status;
type FnCreateTensor = unsafe extern "C" fn(Ptr, *mut c_void, usize, *const i64, usize, c_int, *mut Ptr) -> Status;
type FnGetData = unsafe extern "C" fn(Ptr, *mut *mut c_void) -> Status;
type FnElementCount = unsafe extern "C" fn(Ptr, *mut usize) -> Status;
type FnTypeAndShape = unsafe extern "C" fn(Ptr, *mut Ptr) -> Status;
type FnCreateMemoryInfo = unsafe extern "C" fn(c_int, c_int, *mut Ptr) -> Status;
type FnRelease = unsafe extern "C" fn(Ptr);

/// The resolved entry points of one loaded library.
struct Api {
    get_error_message: FnGetErrorMessage,
    create_env: FnCreateEnv,
    create_session: FnCreateSession,
    run: FnRun,
    create_session_options: FnCreateSessionOptions,
    create_tensor: FnCreateTensor,
    get_data: FnGetData,
    element_count: FnElementCount,
    type_and_shape: FnTypeAndShape,
    create_memory_info: FnCreateMemoryInfo,
    release_env: FnRelease,
    release_status: FnRelease,
    release_memory_info: FnRelease,
    release_session: FnRelease,
    release_value: FnRelease,
    release_type_and_shape: FnRelease,
    release_session_options: FnRelease,
}

fn dl_error() -> String {
    // SAFETY: dlerror returns null or a NUL-terminated string valid until the next dl* call.
    unsafe {
        let e = dlerror();
        if e.is_null() { "unknown error".into() } else { CStr::from_ptr(e).to_string_lossy().into_owned() }
    }
}

impl Api {
    fn load(lib: &Path) -> Result<Api> {
        let cpath = CString::new(lib.as_os_str().as_encoded_bytes()).map_err(|_| err!("Invalid library path {}", lib.display()))?;
        // SAFETY: plain dlopen/dlsym of a library we downloaded; the handle is intentionally never closed
        // (the process keeps the model loaded until exit).
        unsafe {
            let handle = dlopen(cpath.as_ptr(), RTLD_NOW);
            if handle.is_null() {
                return Err(err!("Could not load the ONNX Runtime from {}: {}", lib.display(), dl_error()));
            }
            let sym = dlsym(handle, c"OrtGetApiBase".as_ptr());
            if sym.is_null() {
                return Err(err!("{} is not an ONNX Runtime library (no OrtGetApiBase)", lib.display()));
            }
            let get_base: unsafe extern "C" fn() -> *const ApiBase = std::mem::transmute(sym);
            let base = get_base();
            if base.is_null() {
                return Err(err!("{}: OrtGetApiBase returned null", lib.display()));
            }
            let table = ((*base).get_api)(API_VERSION);
            if table.is_null() {
                return Err(err!("{} is older than the ONNX Runtime 1.21 diff2demo needs; run `diff2demo setup` to fetch it", lib.display()));
            }
            let at = |i: usize| *table.add(i);
            Ok(Api {
                get_error_message: std::mem::transmute(at(idx::GET_ERROR_MESSAGE)),
                create_env: std::mem::transmute(at(idx::CREATE_ENV)),
                create_session: std::mem::transmute(at(idx::CREATE_SESSION)),
                run: std::mem::transmute(at(idx::RUN)),
                create_session_options: std::mem::transmute(at(idx::CREATE_SESSION_OPTIONS)),
                create_tensor: std::mem::transmute(at(idx::CREATE_TENSOR_WITH_DATA)),
                get_data: std::mem::transmute(at(idx::GET_TENSOR_MUTABLE_DATA)),
                element_count: std::mem::transmute(at(idx::GET_TENSOR_ELEMENT_COUNT)),
                type_and_shape: std::mem::transmute(at(idx::GET_TENSOR_TYPE_AND_SHAPE)),
                create_memory_info: std::mem::transmute(at(idx::CREATE_CPU_MEMORY_INFO)),
                release_env: std::mem::transmute(at(idx::RELEASE_ENV)),
                release_status: std::mem::transmute(at(idx::RELEASE_STATUS)),
                release_memory_info: std::mem::transmute(at(idx::RELEASE_MEMORY_INFO)),
                release_session: std::mem::transmute(at(idx::RELEASE_SESSION)),
                release_value: std::mem::transmute(at(idx::RELEASE_VALUE)),
                release_type_and_shape: std::mem::transmute(at(idx::RELEASE_TENSOR_TYPE_AND_SHAPE)),
                release_session_options: std::mem::transmute(at(idx::RELEASE_SESSION_OPTIONS)),
            })
        }
    }

    /// Turn an `OrtStatus*` into a `Result`, releasing the status.
    fn check(&self, what: &str, status: Status) -> Result<()> {
        if status.is_null() {
            return Ok(());
        }
        // SAFETY: status is a live OrtStatus; the message is copied before the status is released.
        unsafe {
            let msg = CStr::from_ptr((self.get_error_message)(status)).to_string_lossy().into_owned();
            (self.release_status)(status);
            Err(err!("ONNX Runtime {what} failed: {msg}"))
        }
    }
}

/// An owned `OrtValue`, released on drop.
struct Value<'a> {
    api: &'a Api,
    ptr: Ptr,
}

impl Drop for Value<'_> {
    fn drop(&mut self) {
        // SAFETY: ptr came from the runtime and is released exactly once.
        unsafe { (self.api.release_value)(self.ptr) }
    }
}

/// One loaded model, ready to run. Created once per process (see `lib.rs`).
pub struct Session {
    api: Api,
    env: Ptr,
    session: Ptr,
    mem: Ptr,
}

// SAFETY: the pointers are only touched through `&self` methods guarded by the caller's mutex.
unsafe impl Send for Session {}

impl Session {
    /// Load `lib` (the ONNX Runtime shared library) and open the model at `model`.
    pub fn load(lib: &Path, model: &Path) -> Result<Session> {
        let api = Api::load(lib)?;
        let cmodel = CString::new(model.as_os_str().as_encoded_bytes()).map_err(|_| err!("Invalid model path"))?;
        // SAFETY: every out-pointer is a local; pointers are released on the error paths below or kept in Session.
        unsafe {
            let (mut env, mut opts, mut session, mut mem) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            api.check("CreateEnv", (api.create_env)(LOG_WARNING, c"diff2demo".as_ptr(), &mut env))?;
            let made = (|| {
                api.check("CreateSessionOptions", (api.create_session_options)(&mut opts))?;
                api.check("CreateSession", (api.create_session)(env, cmodel.as_ptr(), opts, &mut session))?;
                api.check("CreateCpuMemoryInfo", (api.create_memory_info)(ARENA_ALLOCATOR, MEM_TYPE_DEFAULT, &mut mem))
            })();
            if !opts.is_null() {
                (api.release_session_options)(opts);
            }
            if let Err(e) = made {
                if !session.is_null() {
                    (api.release_session)(session);
                }
                (api.release_env)(env);
                return Err(e);
            }
            Ok(Session { api, env, session, mem })
        }
    }

    fn tensor<'a, T>(&'a self, data: &mut [T], shape: &[i64], element: c_int) -> Result<Value<'a>> {
        let mut ptr = std::ptr::null_mut();
        // SAFETY: the tensor borrows `data` without copying; `run` keeps `data` alive until the values drop.
        unsafe {
            let status = (self.api.create_tensor)(
                self.mem,
                data.as_mut_ptr().cast(),
                std::mem::size_of_val(data),
                shape.as_ptr(),
                shape.len(),
                element,
                &mut ptr,
            );
            self.api.check("CreateTensorWithDataAsOrtValue", status)?;
        }
        Ok(Value { api: &self.api, ptr })
    }

    /// Run Kokoro: token ids, one 256-float style row, speed; returns the 24 kHz mono waveform.
    pub fn run(&self, input_ids: &[i64], style: &[f32], speed: f32) -> Result<Vec<f32>> {
        let (mut ids, mut style, mut speed) = (input_ids.to_vec(), style.to_vec(), [speed]);
        let ids_v = self.tensor(&mut ids, &[1, input_ids.len() as i64], ELEMENT_INT64)?;
        let style_shape = [1, style.len() as i64];
        let style_v = self.tensor(&mut style, &style_shape, ELEMENT_FLOAT)?;
        let speed_v = self.tensor(&mut speed, &[1], ELEMENT_FLOAT)?;
        let names = [c"input_ids".as_ptr(), c"style".as_ptr(), c"speed".as_ptr()];
        let inputs = [ids_v.ptr, style_v.ptr, speed_v.ptr];
        let out_names = [c"waveform".as_ptr()];
        let mut out: Ptr = std::ptr::null_mut();
        // SAFETY: names/inputs outlive the call; `out` receives one OrtValue we own and read before it drops.
        unsafe {
            let status = (self.api.run)(self.session, std::ptr::null_mut(), names.as_ptr(), inputs.as_ptr(), 3, out_names.as_ptr(), 1, &mut out);
            self.api.check("Run", status)?;
            let out = Value { api: &self.api, ptr: out };
            let mut info = std::ptr::null_mut();
            self.api.check("GetTensorTypeAndShape", (self.api.type_and_shape)(out.ptr, &mut info))?;
            let mut count = 0usize;
            let counted = self.api.check("GetTensorShapeElementCount", (self.api.element_count)(info, &mut count));
            (self.api.release_type_and_shape)(info);
            counted?;
            let mut data: *mut c_void = std::ptr::null_mut();
            self.api.check("GetTensorMutableData", (self.api.get_data)(out.ptr, &mut data))?;
            if data.is_null() {
                return Err(err!("ONNX Runtime returned an empty waveform"));
            }
            Ok(std::slice::from_raw_parts(data.cast::<f32>(), count).to_vec())
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: each pointer is owned by this Session and released once.
        unsafe {
            (self.api.release_memory_info)(self.mem);
            (self.api.release_session)(self.session);
            (self.api.release_env)(self.env);
        }
    }
}
