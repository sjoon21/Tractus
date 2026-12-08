//! Apple 공식 `mlx-c` 0.8.0 (`libmlxc.dylib`) 동적 `dlopen` 바인딩 및 RAII 래퍼.

/// MLX 버퍼 캐시 상한. 넘는 버퍼는 쓰고 나면 바로 돌려준다. 노트 25개 Qwen3 재색인(2026-12-08): 최고 12.2GB → 2.8GB, 182초 → 117초
pub const CACHE_LIMIT_BYTES: usize = 1 << 30;

#[cfg(target_os = "macos")]
mod imp {
    #![allow(non_camel_case_types, dead_code)]

    use crate::error::{MlxError, Result};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::{CStr, CString};
    use std::os::raw::{c_char, c_int, c_void};
    use std::path::{Path, PathBuf};
    use std::ptr;
    use std::sync::{Mutex, OnceLock};

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct mlx_array {
        pub ctx: *mut c_void,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct mlx_stream {
        pub ctx: *mut c_void,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct mlx_string {
        pub ctx: *mut c_void,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct mlx_map_string_to_array {
        pub ctx: *mut c_void,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct mlx_map_string_to_array_iterator {
        pub ctx: *mut c_void,
        pub map_ctx: *mut c_void,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct mlx_map_string_to_string {
        pub ctx: *mut c_void,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct mlx_vector_array {
        pub ctx: *mut c_void,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct mlx_optional_int {
        pub value: c_int,
        pub has_value: bool,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct mlx_optional_float {
        pub value: f32,
        pub has_value: bool,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    pub struct mlx_optional_dtype {
        pub value: MlxDtype,
        pub has_value: bool,
    }

    #[repr(C)]
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    pub enum MlxDtype {
        Bool = 0,
        UInt8 = 1,
        UInt16 = 2,
        UInt32 = 3,
        UInt64 = 4,
        Int8 = 5,
        Int16 = 6,
        Int32 = 7,
        Int64 = 8,
        Float16 = 9,
        Float32 = 10,
        Float64 = 11,
        BFloat16 = 12,
        Complex64 = 13,
    }

    pub type ErrorHandler = extern "C" fn(msg: *const c_char, data: *mut c_void);

    #[inline]
    fn empty_raw() -> mlx_array {
        mlx_array {
            ctx: ptr::null_mut(),
        }
    }

    struct MlxLib {
        _handle: *mut c_void,
        mlx_set_error_handler:
            unsafe extern "C" fn(ErrorHandler, *mut c_void, Option<extern "C" fn(*mut c_void)>),

        mlx_default_gpu_stream_new: unsafe extern "C" fn() -> mlx_stream,
        mlx_default_cpu_stream_new: unsafe extern "C" fn() -> mlx_stream,
        mlx_stream_free: unsafe extern "C" fn(mlx_stream) -> c_int,

        mlx_string_new: unsafe extern "C" fn() -> mlx_string,
        mlx_string_data: unsafe extern "C" fn(mlx_string) -> *const c_char,
        mlx_string_free: unsafe extern "C" fn(mlx_string) -> c_int,

        mlx_array_new: unsafe extern "C" fn() -> mlx_array,
        mlx_array_free: unsafe extern "C" fn(mlx_array) -> c_int,
        mlx_array_set: unsafe extern "C" fn(*mut mlx_array, mlx_array) -> c_int,
        mlx_array_new_bool: unsafe extern "C" fn(bool) -> mlx_array,
        mlx_array_new_int: unsafe extern "C" fn(c_int) -> mlx_array,
        mlx_array_new_float32: unsafe extern "C" fn(f32) -> mlx_array,
        mlx_array_new_data:
            unsafe extern "C" fn(*const c_void, *const c_int, c_int, MlxDtype) -> mlx_array,
        mlx_array_size: unsafe extern "C" fn(mlx_array) -> usize,
        mlx_array_ndim: unsafe extern "C" fn(mlx_array) -> usize,
        mlx_array_shape: unsafe extern "C" fn(mlx_array) -> *const c_int,
        mlx_array_dim: unsafe extern "C" fn(mlx_array, c_int) -> c_int,
        mlx_array_dtype: unsafe extern "C" fn(mlx_array) -> MlxDtype,
        mlx_array_eval: unsafe extern "C" fn(mlx_array) -> c_int,
        mlx_array_item_float32: unsafe extern "C" fn(*mut f32, mlx_array) -> c_int,
        mlx_array_data_float32: unsafe extern "C" fn(mlx_array) -> *const f32,
        mlx_array_data_int32: unsafe extern "C" fn(mlx_array) -> *const i32,
        mlx_array_data_int64: unsafe extern "C" fn(mlx_array) -> *const i64,
        mlx_array_data_bool: unsafe extern "C" fn(mlx_array) -> *const bool,
        _mlx_array_is_row_contiguous: unsafe extern "C" fn(*mut bool, mlx_array) -> c_int,

        mlx_vector_array_new: unsafe extern "C" fn() -> mlx_vector_array,
        mlx_vector_array_new_data:
            unsafe extern "C" fn(*const mlx_array, usize) -> mlx_vector_array,
        mlx_vector_array_free: unsafe extern "C" fn(mlx_vector_array) -> c_int,
        mlx_vector_array_size: unsafe extern "C" fn(mlx_vector_array) -> usize,
        mlx_vector_array_get:
            unsafe extern "C" fn(*mut mlx_array, mlx_vector_array, usize) -> c_int,
        mlx_eval: unsafe extern "C" fn(mlx_vector_array) -> c_int,

        mlx_map_string_to_array_new: unsafe extern "C" fn() -> mlx_map_string_to_array,
        mlx_map_string_to_array_free: unsafe extern "C" fn(mlx_map_string_to_array) -> c_int,
        mlx_map_string_to_array_iterator_new:
            unsafe extern "C" fn(mlx_map_string_to_array) -> mlx_map_string_to_array_iterator,
        mlx_map_string_to_array_iterator_free:
            unsafe extern "C" fn(mlx_map_string_to_array_iterator) -> c_int,
        mlx_map_string_to_array_iterator_next:
            unsafe extern "C" fn(*mut *const c_char, *mut mlx_array, mlx_map_string_to_array_iterator)
                -> c_int,
        mlx_map_string_to_string_new: unsafe extern "C" fn() -> mlx_map_string_to_string,
        mlx_map_string_to_string_free: unsafe extern "C" fn(mlx_map_string_to_string) -> c_int,
        mlx_load_safetensors: unsafe extern "C" fn(
            *mut mlx_map_string_to_array,
            *mut mlx_map_string_to_string,
            *const c_char,
            mlx_stream,
        ) -> c_int,

        mlx_clear_cache: unsafe extern "C" fn() -> c_int,
        mlx_get_active_memory: unsafe extern "C" fn(*mut usize) -> c_int,
        mlx_get_peak_memory: unsafe extern "C" fn(*mut usize) -> c_int,
        mlx_get_cache_memory: unsafe extern "C" fn(*mut usize) -> c_int,
        mlx_reset_peak_memory: unsafe extern "C" fn() -> c_int,
        mlx_set_cache_limit: unsafe extern "C" fn(*mut usize, usize) -> c_int,

        mlx_contiguous: unsafe extern "C" fn(*mut mlx_array, mlx_array, bool, mlx_stream) -> c_int,
        mlx_astype: unsafe extern "C" fn(*mut mlx_array, mlx_array, MlxDtype, mlx_stream) -> c_int,
        mlx_add: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_subtract:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_multiply:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_divide: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_maximum:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_matmul: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_addmm: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            mlx_array,
            mlx_array,
            f32,
            f32,
            mlx_stream,
        ) -> c_int,
        mlx_sigmoid: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_tanh: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_erf: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_exp: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_log: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_sin: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_cos: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_sqrt: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_rsqrt: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_square: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_equal: unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_array, mlx_stream) -> c_int,
        mlx_where: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            mlx_array,
            mlx_array,
            mlx_stream,
        ) -> c_int,
        mlx_zeros:
            unsafe extern "C" fn(*mut mlx_array, *const c_int, usize, MlxDtype, mlx_stream)
                -> c_int,
        mlx_full: unsafe extern "C" fn(
            *mut mlx_array,
            *const c_int,
            usize,
            mlx_array,
            MlxDtype,
            mlx_stream,
        ) -> c_int,
        mlx_arange:
            unsafe extern "C" fn(*mut mlx_array, f64, f64, f64, MlxDtype, mlx_stream) -> c_int,
        mlx_argmax_axis:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, c_int, bool, mlx_stream) -> c_int,
        mlx_softmax_axis:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, c_int, bool, mlx_stream) -> c_int,
        mlx_logsumexp_axis:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, c_int, bool, mlx_stream) -> c_int,
        mlx_sum_axes: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            *const c_int,
            usize,
            bool,
            mlx_stream,
        ) -> c_int,
        mlx_mean_axes: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            *const c_int,
            usize,
            bool,
            mlx_stream,
        ) -> c_int,
        mlx_mean_axis:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, c_int, bool, mlx_stream) -> c_int,
        mlx_prod_axes: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            *const c_int,
            usize,
            bool,
            mlx_stream,
        ) -> c_int,
        mlx_reshape:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, *const c_int, usize, mlx_stream)
                -> c_int,
        mlx_transpose_axes:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, *const c_int, usize, mlx_stream)
                -> c_int,
        mlx_broadcast_to:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, *const c_int, usize, mlx_stream)
                -> c_int,
        mlx_slice: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            *const c_int,
            usize,
            *const c_int,
            usize,
            *const c_int,
            usize,
            mlx_stream,
        ) -> c_int,
        mlx_slice_update: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            mlx_array,
            *const c_int,
            usize,
            *const c_int,
            usize,
            *const c_int,
            usize,
            mlx_stream,
        ) -> c_int,
        mlx_take_axis:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_array, c_int, mlx_stream) -> c_int,
        mlx_concatenate_axis:
            unsafe extern "C" fn(*mut mlx_array, mlx_vector_array, c_int, mlx_stream) -> c_int,
        mlx_stack_axis:
            unsafe extern "C" fn(*mut mlx_array, mlx_vector_array, c_int, mlx_stream) -> c_int,
        mlx_split: unsafe extern "C" fn(
            *mut mlx_vector_array,
            mlx_array,
            c_int,
            c_int,
            mlx_stream,
        ) -> c_int,
        mlx_squeeze_axes:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, *const c_int, usize, mlx_stream)
                -> c_int,
        mlx_expand_dims_axes:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, *const c_int, usize, mlx_stream)
                -> c_int,
        mlx_pad: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            *const c_int,
            usize,
            *const c_int,
            usize,
            *const c_int,
            usize,
            mlx_array,
            *const c_char,
            mlx_stream,
        ) -> c_int,
        mlx_conv1d: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            mlx_array,
            c_int,
            c_int,
            c_int,
            c_int,
            mlx_stream,
        ) -> c_int,
        mlx_conv2d: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            mlx_array,
            c_int,
            c_int,
            c_int,
            c_int,
            c_int,
            c_int,
            c_int,
            mlx_stream,
        ) -> c_int,
        mlx_dequantize: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            mlx_array,
            mlx_array,
            mlx_optional_int,
            mlx_optional_int,
            *const c_char,
            mlx_array,
            mlx_optional_dtype,
            mlx_stream,
        ) -> c_int,
        mlx_quantized_matmul: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            mlx_array,
            mlx_array,
            mlx_array,
            bool,
            mlx_optional_int,
            mlx_optional_int,
            *const c_char,
            mlx_stream,
        ) -> c_int,
        mlx_fast_rms_norm:
            unsafe extern "C" fn(*mut mlx_array, mlx_array, mlx_array, f32, mlx_stream) -> c_int,
        mlx_fast_layer_norm: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            mlx_array,
            mlx_array,
            f32,
            mlx_stream,
        ) -> c_int,
        mlx_fast_rope: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            c_int,
            bool,
            mlx_optional_float,
            f32,
            c_int,
            mlx_array,
            mlx_stream,
        ) -> c_int,
        mlx_fast_scaled_dot_product_attention: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            mlx_array,
            mlx_array,
            f32,
            *const c_char,
            mlx_array,
            mlx_array,
            bool,
            mlx_stream,
        ) -> c_int,
        mlx_linalg_norm_l2: unsafe extern "C" fn(
            *mut mlx_array,
            mlx_array,
            *const c_int,
            usize,
            bool,
            mlx_stream,
        ) -> c_int,
    }

    unsafe impl Send for MlxLib {}
    unsafe impl Sync for MlxLib {}

    static LIB: OnceLock<&'static MlxLib> = OnceLock::new();
    static INIT_LOCK: Mutex<()> = Mutex::new(());

    thread_local! {
        static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    extern "C" fn error_cb(msg: *const c_char, _data: *mut c_void) {
        if msg.is_null() {
            return;
        }
        let text = unsafe { CStr::from_ptr(msg) }
            .to_string_lossy()
            .into_owned();
        LAST_ERROR.with(|slot| {
            *slot.borrow_mut() = Some(text);
        });
    }

    fn take_last_error() -> Option<String> {
        LAST_ERROR.with(|slot| slot.borrow_mut().take())
    }

    unsafe fn sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Result<T> {
        let ptr = libc::dlsym(handle, name.as_ptr());
        if ptr.is_null() {
            let err = dl_error_str();
            return Err(MlxError::LibraryLoad(format!(
                "심볼 {} 없음 ({err})",
                name.to_string_lossy()
            )));
        }
        Ok(std::mem::transmute_copy::<*mut c_void, T>(&ptr))
    }

    fn dl_error_str() -> String {
        let p = unsafe { libc::dlerror() };
        if p.is_null() {
            "unknown dlerror".to_string()
        } else {
            unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
        }
    }

    fn candidate_paths() -> Vec<String> {
        let mut out = Vec::new();
        if let Ok(env_path) = std::env::var("TRACTUS_MLXC_LIB") {
            let trimmed = env_path.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                let mut dirs = vec![parent.join("lib").join("libmlxc.dylib")];
                if let Some(grand) = parent.parent() {
                    dirs.push(grand.join("lib").join("libmlxc.dylib"));
                    dirs.push(grand.join("Resources").join("lib").join("libmlxc.dylib"));
                    dirs.push(
                        grand
                            .join("Resources")
                            .join("runtime")
                            .join("lib")
                            .join("libmlxc.dylib"),
                    );
                }
                for cand in dirs {
                    if let Some(s) = cand.to_str() {
                        out.push(s.to_string());
                    }
                }
            }
        }
        out.push("/opt/homebrew/opt/mlx-c/lib/libmlxc.dylib".to_string());
        out.push("/usr/local/opt/mlx-c/lib/libmlxc.dylib".to_string());
        out.push("libmlxc.dylib".to_string());
        out
    }

    fn try_open_lib() -> Result<MlxLib> {
        let mut errs = Vec::new();
        let mut opened: *mut c_void = ptr::null_mut();
        for cand in candidate_paths() {
            let is_bare = !cand.contains('/');
            if !is_bare && !PathBuf::from(&cand).is_file() {
                continue;
            }
            let Ok(cpath) = CString::new(cand.as_str()) else {
                continue;
            };
            let h = unsafe { libc::dlopen(cpath.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            if !h.is_null() {
                opened = h;
                break;
            }
            errs.push(format!("{cand}: {}", dl_error_str()));
        }
        if opened.is_null() {
            return Err(MlxError::LibraryLoad(if errs.is_empty() {
                "libmlxc.dylib을 찾지 못했습니다".to_string()
            } else {
                errs.join("; ")
            }));
        }

        let load_syms = || -> Result<MlxLib> {
            unsafe {
                Ok(MlxLib {
                    _handle: opened,
                    mlx_set_error_handler: sym(opened, c"mlx_set_error_handler")?,
                    mlx_default_gpu_stream_new: sym(opened, c"mlx_default_gpu_stream_new")?,
                    mlx_default_cpu_stream_new: sym(opened, c"mlx_default_cpu_stream_new")?,
                    mlx_stream_free: sym(opened, c"mlx_stream_free")?,
                    mlx_string_new: sym(opened, c"mlx_string_new")?,
                    mlx_string_data: sym(opened, c"mlx_string_data")?,
                    mlx_string_free: sym(opened, c"mlx_string_free")?,
                    mlx_array_new: sym(opened, c"mlx_array_new")?,
                    mlx_array_free: sym(opened, c"mlx_array_free")?,
                    mlx_array_set: sym(opened, c"mlx_array_set")?,
                    mlx_array_new_bool: sym(opened, c"mlx_array_new_bool")?,
                    mlx_array_new_int: sym(opened, c"mlx_array_new_int")?,
                    mlx_array_new_float32: sym(opened, c"mlx_array_new_float32")?,
                    mlx_array_new_data: sym(opened, c"mlx_array_new_data")?,
                    mlx_array_size: sym(opened, c"mlx_array_size")?,
                    mlx_array_ndim: sym(opened, c"mlx_array_ndim")?,
                    mlx_array_shape: sym(opened, c"mlx_array_shape")?,
                    mlx_array_dim: sym(opened, c"mlx_array_dim")?,
                    mlx_array_dtype: sym(opened, c"mlx_array_dtype")?,
                    mlx_array_eval: sym(opened, c"mlx_array_eval")?,
                    mlx_array_item_float32: sym(opened, c"mlx_array_item_float32")?,
                    mlx_array_data_float32: sym(opened, c"mlx_array_data_float32")?,
                    mlx_array_data_int32: sym(opened, c"mlx_array_data_int32")?,
                    mlx_array_data_int64: sym(opened, c"mlx_array_data_int64")?,
                    mlx_array_data_bool: sym(opened, c"mlx_array_data_bool")?,
                    _mlx_array_is_row_contiguous: sym(opened, c"_mlx_array_is_row_contiguous")?,
                    mlx_vector_array_new: sym(opened, c"mlx_vector_array_new")?,
                    mlx_vector_array_new_data: sym(opened, c"mlx_vector_array_new_data")?,
                    mlx_vector_array_free: sym(opened, c"mlx_vector_array_free")?,
                    mlx_vector_array_size: sym(opened, c"mlx_vector_array_size")?,
                    mlx_vector_array_get: sym(opened, c"mlx_vector_array_get")?,
                    mlx_eval: sym(opened, c"mlx_eval")?,
                    mlx_map_string_to_array_new: sym(opened, c"mlx_map_string_to_array_new")?,
                    mlx_map_string_to_array_free: sym(opened, c"mlx_map_string_to_array_free")?,
                    mlx_map_string_to_array_iterator_new: sym(
                        opened,
                        c"mlx_map_string_to_array_iterator_new",
                    )?,
                    mlx_map_string_to_array_iterator_free: sym(
                        opened,
                        c"mlx_map_string_to_array_iterator_free",
                    )?,
                    mlx_map_string_to_array_iterator_next: sym(
                        opened,
                        c"mlx_map_string_to_array_iterator_next",
                    )?,
                    mlx_map_string_to_string_new: sym(opened, c"mlx_map_string_to_string_new")?,
                    mlx_map_string_to_string_free: sym(opened, c"mlx_map_string_to_string_free")?,
                    mlx_load_safetensors: sym(opened, c"mlx_load_safetensors")?,
                    mlx_clear_cache: sym(opened, c"mlx_clear_cache")?,
                    mlx_get_active_memory: sym(opened, c"mlx_get_active_memory")?,
                    mlx_get_peak_memory: sym(opened, c"mlx_get_peak_memory")?,
                    mlx_get_cache_memory: sym(opened, c"mlx_get_cache_memory")?,
                    mlx_reset_peak_memory: sym(opened, c"mlx_reset_peak_memory")?,
                    mlx_set_cache_limit: sym(opened, c"mlx_set_cache_limit")?,
                    mlx_contiguous: sym(opened, c"mlx_contiguous")?,
                    mlx_astype: sym(opened, c"mlx_astype")?,
                    mlx_add: sym(opened, c"mlx_add")?,
                    mlx_subtract: sym(opened, c"mlx_subtract")?,
                    mlx_multiply: sym(opened, c"mlx_multiply")?,
                    mlx_divide: sym(opened, c"mlx_divide")?,
                    mlx_maximum: sym(opened, c"mlx_maximum")?,
                    mlx_matmul: sym(opened, c"mlx_matmul")?,
                    mlx_addmm: sym(opened, c"mlx_addmm")?,
                    mlx_sigmoid: sym(opened, c"mlx_sigmoid")?,
                    mlx_tanh: sym(opened, c"mlx_tanh")?,
                    mlx_erf: sym(opened, c"mlx_erf")?,
                    mlx_exp: sym(opened, c"mlx_exp")?,
                    mlx_log: sym(opened, c"mlx_log")?,
                    mlx_sin: sym(opened, c"mlx_sin")?,
                    mlx_cos: sym(opened, c"mlx_cos")?,
                    mlx_sqrt: sym(opened, c"mlx_sqrt")?,
                    mlx_rsqrt: sym(opened, c"mlx_rsqrt")?,
                    mlx_square: sym(opened, c"mlx_square")?,
                    mlx_equal: sym(opened, c"mlx_equal")?,
                    mlx_where: sym(opened, c"mlx_where")?,
                    mlx_zeros: sym(opened, c"mlx_zeros")?,
                    mlx_full: sym(opened, c"mlx_full")?,
                    mlx_arange: sym(opened, c"mlx_arange")?,
                    mlx_argmax_axis: sym(opened, c"mlx_argmax_axis")?,
                    mlx_softmax_axis: sym(opened, c"mlx_softmax_axis")?,
                    mlx_logsumexp_axis: sym(opened, c"mlx_logsumexp_axis")?,
                    mlx_sum_axes: sym(opened, c"mlx_sum_axes")?,
                    mlx_mean_axes: sym(opened, c"mlx_mean_axes")?,
                    mlx_mean_axis: sym(opened, c"mlx_mean_axis")?,
                    mlx_prod_axes: sym(opened, c"mlx_prod_axes")?,
                    mlx_reshape: sym(opened, c"mlx_reshape")?,
                    mlx_transpose_axes: sym(opened, c"mlx_transpose_axes")?,
                    mlx_broadcast_to: sym(opened, c"mlx_broadcast_to")?,
                    mlx_slice: sym(opened, c"mlx_slice")?,
                    mlx_slice_update: sym(opened, c"mlx_slice_update")?,
                    mlx_take_axis: sym(opened, c"mlx_take_axis")?,
                    mlx_concatenate_axis: sym(opened, c"mlx_concatenate_axis")?,
                    mlx_stack_axis: sym(opened, c"mlx_stack_axis")?,
                    mlx_split: sym(opened, c"mlx_split")?,
                    mlx_squeeze_axes: sym(opened, c"mlx_squeeze_axes")?,
                    mlx_expand_dims_axes: sym(opened, c"mlx_expand_dims_axes")?,
                    mlx_pad: sym(opened, c"mlx_pad")?,
                    mlx_conv1d: sym(opened, c"mlx_conv1d")?,
                    mlx_conv2d: sym(opened, c"mlx_conv2d")?,
                    mlx_dequantize: sym(opened, c"mlx_dequantize")?,
                    mlx_quantized_matmul: sym(opened, c"mlx_quantized_matmul")?,
                    mlx_fast_rms_norm: sym(opened, c"mlx_fast_rms_norm")?,
                    mlx_fast_layer_norm: sym(opened, c"mlx_fast_layer_norm")?,
                    mlx_fast_rope: sym(opened, c"mlx_fast_rope")?,
                    mlx_fast_scaled_dot_product_attention: sym(
                        opened,
                        c"mlx_fast_scaled_dot_product_attention",
                    )?,
                    mlx_linalg_norm_l2: sym(opened, c"mlx_linalg_norm_l2")?,
                })
            }
        };

        match load_syms() {
            Ok(lib) => {
                unsafe {
                    (lib.mlx_set_error_handler)(error_cb, ptr::null_mut(), None);
                    // 캐시 상한이 없으면 MLX가 다 쓴 GPU 버퍼를 기기 메모리만큼 쥐고 있다(색인 한 번에 11GB). 앱은 엔진을 한 프로세스에 오래 두므로 묶는다
                    let mut prev = 0usize;
                    (lib.mlx_set_cache_limit)(&mut prev, super::CACHE_LIMIT_BYTES);
                }
                Ok(lib)
            }
            Err(e) => {
                unsafe {
                    libc::dlclose(opened);
                }
                Err(e)
            }
        }
    }

    fn lib() -> Result<&'static MlxLib> {
        if let Some(l) = LIB.get() {
            return Ok(*l);
        }
        let _guard = INIT_LOCK.lock().unwrap();
        if let Some(l) = LIB.get() {
            return Ok(*l);
        }
        let loaded: &'static MlxLib = Box::leak(Box::new(try_open_lib()?));
        let _ = LIB.set(loaded);
        Ok(loaded)
    }

    pub fn is_available() -> bool {
        lib().is_ok() && Stream::default_gpu().is_ok()
    }

    fn check(rc: c_int, op: &str) -> Result<()> {
        if rc == 0 {
            let _ = take_last_error();
            return Ok(());
        }
        let detail = take_last_error().unwrap_or_default();
        if detail.is_empty() {
            Err(MlxError::Runtime(format!("{op} failed ({rc})")))
        } else {
            Err(MlxError::Runtime(format!("{op} failed ({rc}): {detail}")))
        }
    }

    pub struct Stream {
        lib: &'static MlxLib,
        raw: mlx_stream,
    }

    unsafe impl Send for Stream {}

    impl Stream {
        pub fn default_gpu() -> Result<Self> {
            let l = lib()?;
            let raw = unsafe { (l.mlx_default_gpu_stream_new)() };
            if raw.ctx.is_null() {
                return Err(MlxError::Runtime("mlx_default_gpu_stream_new null".into()));
            }
            Ok(Self { lib: l, raw })
        }

        pub fn default_cpu() -> Result<Self> {
            let l = lib()?;
            let raw = unsafe { (l.mlx_default_cpu_stream_new)() };
            if raw.ctx.is_null() {
                return Err(MlxError::Runtime("mlx_default_cpu_stream_new null".into()));
            }
            Ok(Self { lib: l, raw })
        }
    }

    impl Drop for Stream {
        fn drop(&mut self) {
            if !self.raw.ctx.is_null() {
                unsafe {
                    (self.lib.mlx_stream_free)(self.raw);
                }
            }
        }
    }

    pub struct MlxArray {
        lib: &'static MlxLib,
        raw: mlx_array,
    }

    unsafe impl Send for MlxArray {}

    impl MlxArray {
        pub fn from_f32(data: &[f32], shape: &[i32]) -> Result<Self> {
            let l = lib()?;
            let raw = unsafe {
                (l.mlx_array_new_data)(
                    data.as_ptr().cast(),
                    shape.as_ptr(),
                    shape.len() as c_int,
                    MlxDtype::Float32,
                )
            };
            if raw.ctx.is_null() {
                return Err(MlxError::Runtime("mlx_array_new_data(f32) null".into()));
            }
            Ok(Self { lib: l, raw })
        }

        pub fn from_i32(data: &[i32], shape: &[i32]) -> Result<Self> {
            let l = lib()?;
            let raw = unsafe {
                (l.mlx_array_new_data)(
                    data.as_ptr().cast(),
                    shape.as_ptr(),
                    shape.len() as c_int,
                    MlxDtype::Int32,
                )
            };
            if raw.ctx.is_null() {
                return Err(MlxError::Runtime("mlx_array_new_data(i32) null".into()));
            }
            Ok(Self { lib: l, raw })
        }

        pub fn from_i64(data: &[i64], shape: &[i32]) -> Result<Self> {
            let l = lib()?;
            let raw = unsafe {
                (l.mlx_array_new_data)(
                    data.as_ptr().cast(),
                    shape.as_ptr(),
                    shape.len() as c_int,
                    MlxDtype::Int64,
                )
            };
            if raw.ctx.is_null() {
                return Err(MlxError::Runtime("mlx_array_new_data(i64) null".into()));
            }
            Ok(Self { lib: l, raw })
        }

        pub fn from_bool(data: &[bool], shape: &[i32]) -> Result<Self> {
            let l = lib()?;
            let bytes: Vec<u8> = data.iter().map(|&b| u8::from(b)).collect();
            let raw = unsafe {
                (l.mlx_array_new_data)(
                    bytes.as_ptr().cast(),
                    shape.as_ptr(),
                    shape.len() as c_int,
                    MlxDtype::Bool,
                )
            };
            if raw.ctx.is_null() {
                return Err(MlxError::Runtime("mlx_array_new_data(bool) null".into()));
            }
            Ok(Self { lib: l, raw })
        }

        pub fn scalar_f32(val: f32) -> Result<Self> {
            let l = lib()?;
            let raw = unsafe { (l.mlx_array_new_float32)(val) };
            if raw.ctx.is_null() {
                return Err(MlxError::Runtime("mlx_array_new_float32 null".into()));
            }
            Ok(Self { lib: l, raw })
        }

        pub fn scalar_i32(val: i32) -> Result<Self> {
            let l = lib()?;
            let raw = unsafe { (l.mlx_array_new_int)(val) };
            if raw.ctx.is_null() {
                return Err(MlxError::Runtime("mlx_array_new_int null".into()));
            }
            Ok(Self { lib: l, raw })
        }

        pub fn scalar_bool(val: bool) -> Result<Self> {
            let l = lib()?;
            let raw = unsafe { (l.mlx_array_new_bool)(val) };
            if raw.ctx.is_null() {
                return Err(MlxError::Runtime("mlx_array_new_bool null".into()));
            }
            Ok(Self { lib: l, raw })
        }

        pub fn dtype(&self) -> MlxDtype {
            unsafe { (self.lib.mlx_array_dtype)(self.raw) }
        }

        pub fn ndim(&self) -> usize {
            unsafe { (self.lib.mlx_array_ndim)(self.raw) }
        }

        pub fn shape(&self) -> Vec<i32> {
            unsafe {
                let ndim = (self.lib.mlx_array_ndim)(self.raw);
                if ndim == 0 {
                    return Vec::new();
                }
                let ptr = (self.lib.mlx_array_shape)(self.raw);
                std::slice::from_raw_parts(ptr, ndim).to_vec()
            }
        }

        pub fn size(&self) -> usize {
            unsafe { (self.lib.mlx_array_size)(self.raw) }
        }

        pub fn eval(&self) -> Result<()> {
            check(unsafe { (self.lib.mlx_array_eval)(self.raw) }, "mlx_array_eval")
        }

        pub fn eval_many(arrays: &[&MlxArray]) -> Result<()> {
            let Some(first) = arrays.first() else {
                return Ok(());
            };
            let l = first.lib;
            let raws: Vec<mlx_array> = arrays.iter().map(|a| a.raw).collect();
            let vec = unsafe { (l.mlx_vector_array_new_data)(raws.as_ptr(), raws.len()) };
            let rc = unsafe { (l.mlx_eval)(vec) };
            unsafe {
                (l.mlx_vector_array_free)(vec);
            }
            check(rc, "mlx_eval")
        }

        pub fn astype(&self, dtype: MlxDtype, s: &Stream) -> Result<Self> {
            let mut out = unsafe { (self.lib.mlx_array_new)() };
            let rc = unsafe { (self.lib.mlx_astype)(&mut out, self.raw, dtype, s.raw) };
            check(rc, "mlx_astype")?;
            Ok(Self {
                lib: self.lib,
                raw: out,
            })
        }

        pub fn astype_f32(&self, s: &Stream) -> Result<Self> {
            self.astype(MlxDtype::Float32, s)
        }

        pub fn item_f32(&self, s: &Stream) -> Result<f32> {
            let arr = if self.dtype() == MlxDtype::Float32 {
                self.clone()
            } else {
                self.astype_f32(s)?
            };
            arr.eval()?;
            let mut out = 0.0_f32;
            check(
                unsafe { (self.lib.mlx_array_item_float32)(&mut out, arr.raw) },
                "mlx_array_item_float32",
            )?;
            Ok(out)
        }

        fn to_contiguous_dtype(&self, dtype: MlxDtype, s: &Stream) -> Result<Self> {
            let typed = if self.dtype() == dtype {
                self.clone()
            } else {
                self.astype(dtype, s)?
            };
            let mut is_row_contig = false;
            check(
                unsafe { (self.lib._mlx_array_is_row_contiguous)(&mut is_row_contig, typed.raw) },
                "_mlx_array_is_row_contiguous",
            )?;
            if is_row_contig {
                Ok(typed)
            } else {
                let mut c = unsafe { (self.lib.mlx_array_new)() };
                check(
                    unsafe { (self.lib.mlx_contiguous)(&mut c, typed.raw, false, s.raw) },
                    "mlx_contiguous",
                )?;
                Ok(Self {
                    lib: self.lib,
                    raw: c,
                })
            }
        }

        pub fn to_vec_f32(&self, s: &Stream) -> Result<Vec<f32>> {
            let contig = self.to_contiguous_dtype(MlxDtype::Float32, s)?;
            contig.eval()?;
            let n = contig.size();
            if n == 0 {
                return Ok(Vec::new());
            }
            let ptr = unsafe { (self.lib.mlx_array_data_float32)(contig.raw) };
            if ptr.is_null() {
                return Err(MlxError::Runtime("mlx_array_data_float32 null".into()));
            }
            Ok(unsafe { std::slice::from_raw_parts(ptr, n) }.to_vec())
        }

        pub fn to_vec_i32(&self, s: &Stream) -> Result<Vec<i32>> {
            let contig = self.to_contiguous_dtype(MlxDtype::Int32, s)?;
            contig.eval()?;
            let n = contig.size();
            if n == 0 {
                return Ok(Vec::new());
            }
            let ptr = unsafe { (self.lib.mlx_array_data_int32)(contig.raw) };
            if ptr.is_null() {
                return Err(MlxError::Runtime("mlx_array_data_int32 null".into()));
            }
            Ok(unsafe { std::slice::from_raw_parts(ptr, n) }.to_vec())
        }

        pub fn item_i32(&self, s: &Stream) -> Result<i32> {
            let v = self.to_vec_i32(s)?;
            if v.len() != 1 {
                return Err(MlxError::Runtime(format!(
                    "item_i32 expected size 1, got {}",
                    v.len()
                )));
            }
            Ok(v[0])
        }
    }

    impl Clone for MlxArray {
        fn clone(&self) -> Self {
            let mut out = unsafe { (self.lib.mlx_array_new)() };
            let rc = unsafe { (self.lib.mlx_array_set)(&mut out, self.raw) };
            assert_eq!(rc, 0, "mlx_array_set failed");
            Self {
                lib: self.lib,
                raw: out,
            }
        }
    }

    impl Drop for MlxArray {
        fn drop(&mut self) {
            if !self.raw.ctx.is_null() {
                unsafe {
                    (self.lib.mlx_array_free)(self.raw);
                }
            }
        }
    }

    pub fn load_safetensors(path: &Path, s: &Stream) -> Result<HashMap<String, MlxArray>> {
        let l = lib()?;
        let cpath = CString::new(path.to_str().ok_or_else(|| {
            MlxError::Model(format!("UTF-8이 아닌 경로: {}", path.display()))
        })?)
        .map_err(|_| MlxError::Model("모델 경로에 NUL 바이트가 있습니다".into()))?;
        let mut map = unsafe { (l.mlx_map_string_to_array_new)() };
        let mut meta = unsafe { (l.mlx_map_string_to_string_new)() };
        let rc = unsafe { (l.mlx_load_safetensors)(&mut map, &mut meta, cpath.as_ptr(), s.raw) };
        if rc != 0 {
            unsafe {
                (l.mlx_map_string_to_array_free)(map);
                (l.mlx_map_string_to_string_free)(meta);
            }
            check(rc, "mlx_load_safetensors")?;
            unreachable!();
        }

        let it = unsafe { (l.mlx_map_string_to_array_iterator_new)(map) };
        let mut out = HashMap::new();
        loop {
            let mut key_ptr: *const c_char = ptr::null();
            let mut val = unsafe { (l.mlx_array_new)() };
            let r = unsafe { (l.mlx_map_string_to_array_iterator_next)(&mut key_ptr, &mut val, it) };
            if r != 0 {
                unsafe {
                    (l.mlx_array_free)(val);
                }
                break;
            }
            let key = unsafe { CStr::from_ptr(key_ptr) }
                .to_string_lossy()
                .into_owned();
            out.insert(key, MlxArray { lib: l, raw: val });
        }
        unsafe {
            (l.mlx_map_string_to_array_iterator_free)(it);
            (l.mlx_map_string_to_array_free)(map);
            (l.mlx_map_string_to_string_free)(meta);
        }
        Ok(out)
    }

    pub fn load_safetensors_dir(model_dir: &Path, s: &Stream) -> Result<HashMap<String, MlxArray>> {
        let single = model_dir.join("model.safetensors");
        if single.is_file() {
            return load_safetensors(&single, s);
        }
        let mut shards: Vec<PathBuf> = std::fs::read_dir(model_dir)?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension().and_then(|e| e.to_str()) == Some("safetensors")
                    && !p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with('.'))
            })
            .collect();
        shards.sort();
        if shards.is_empty() {
            return Err(MlxError::Model(format!(
                "safetensors 파일 없음: {}",
                model_dir.display()
            )));
        }
        let mut out = HashMap::new();
        for p in shards {
            out.extend(load_safetensors(&p, s)?);
        }
        Ok(out)
    }

    pub fn zeros(shape: &[i32], dtype: MlxDtype, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_zeros)(&mut out, shape.as_ptr(), shape.len(), dtype, s.raw) },
            "mlx_zeros",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn full(shape: &[i32], val: &MlxArray, dtype: MlxDtype, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_full)(
                    &mut out,
                    shape.as_ptr(),
                    shape.len(),
                    val.raw,
                    dtype,
                    s.raw,
                )
            },
            "mlx_full",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn arange(start: f64, stop: f64, step: f64, dtype: MlxDtype, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_arange)(&mut out, start, stop, step, dtype, s.raw) },
            "mlx_arange",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn add(a: &MlxArray, b: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(unsafe { (s.lib.mlx_add)(&mut out, a.raw, b.raw, s.raw) }, "mlx_add")?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn subtract(a: &MlxArray, b: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_subtract)(&mut out, a.raw, b.raw, s.raw) },
            "mlx_subtract",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn multiply(a: &MlxArray, b: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_multiply)(&mut out, a.raw, b.raw, s.raw) },
            "mlx_multiply",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn divide(a: &MlxArray, b: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_divide)(&mut out, a.raw, b.raw, s.raw) },
            "mlx_divide",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn maximum(a: &MlxArray, b: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_maximum)(&mut out, a.raw, b.raw, s.raw) },
            "mlx_maximum",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn relu(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let zero = MlxArray::scalar_f32(0.0)?;
        maximum(a, &zero, s)
    }

    pub fn matmul(a: &MlxArray, b: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_matmul)(&mut out, a.raw, b.raw, s.raw) },
            "mlx_matmul",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn addmm(
        c: &MlxArray,
        a: &MlxArray,
        b: &MlxArray,
        alpha: f32,
        beta: f32,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_addmm)(&mut out, c.raw, a.raw, b.raw, alpha, beta, s.raw) },
            "mlx_addmm",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn sigmoid(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_sigmoid)(&mut out, a.raw, s.raw) },
            "mlx_sigmoid",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn tanh(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(unsafe { (s.lib.mlx_tanh)(&mut out, a.raw, s.raw) }, "mlx_tanh")?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn erf(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(unsafe { (s.lib.mlx_erf)(&mut out, a.raw, s.raw) }, "mlx_erf")?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn gelu(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let dt = a.dtype();
        let inv_sqrt2 = MlxArray::scalar_f32(std::f32::consts::FRAC_1_SQRT_2)?.astype(dt, s)?;
        let half = MlxArray::scalar_f32(0.5)?.astype(dt, s)?;
        let one = MlxArray::scalar_f32(1.0)?.astype(dt, s)?;
        let inner = multiply(a, &inv_sqrt2, s)?;
        let e = erf(&inner, s)?;
        let one_plus = add(&one, &e, s)?;
        let scaled = multiply(a, &half, s)?;
        multiply(&scaled, &one_plus, s)
    }

    pub fn exp(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(unsafe { (s.lib.mlx_exp)(&mut out, a.raw, s.raw) }, "mlx_exp")?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn log(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(unsafe { (s.lib.mlx_log)(&mut out, a.raw, s.raw) }, "mlx_log")?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn sin(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(unsafe { (s.lib.mlx_sin)(&mut out, a.raw, s.raw) }, "mlx_sin")?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn cos(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(unsafe { (s.lib.mlx_cos)(&mut out, a.raw, s.raw) }, "mlx_cos")?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn argmax_axis(a: &MlxArray, axis: i32, keepdims: bool, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_argmax_axis)(&mut out, a.raw, axis, keepdims, s.raw) },
            "mlx_argmax_axis",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn softmax_axis(a: &MlxArray, axis: i32, precise: bool, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_softmax_axis)(&mut out, a.raw, axis, precise, s.raw) },
            "mlx_softmax_axis",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn logsumexp_axis(
        a: &MlxArray,
        axis: i32,
        keepdims: bool,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_logsumexp_axis)(&mut out, a.raw, axis, keepdims, s.raw) },
            "mlx_logsumexp_axis",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn sqrt(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_sqrt)(&mut out, a.raw, s.raw) },
            "mlx_sqrt",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn rsqrt(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_rsqrt)(&mut out, a.raw, s.raw) },
            "mlx_rsqrt",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn square(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_square)(&mut out, a.raw, s.raw) },
            "mlx_square",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn equal(a: &MlxArray, b: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_equal)(&mut out, a.raw, b.raw, s.raw) },
            "mlx_equal",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn where_op(cond: &MlxArray, x: &MlxArray, y: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_where)(&mut out, cond.raw, x.raw, y.raw, s.raw) },
            "mlx_where",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn mean_axes(a: &MlxArray, axes: &[i32], keepdims: bool, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_mean_axes)(&mut out, a.raw, axes.as_ptr(), axes.len(), keepdims, s.raw)
            },
            "mlx_mean_axes",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn mean_axis(a: &MlxArray, axis: i32, keepdims: bool, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_mean_axis)(&mut out, a.raw, axis, keepdims, s.raw) },
            "mlx_mean_axis",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn prod_axes(a: &MlxArray, axes: &[i32], keepdims: bool, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_prod_axes)(&mut out, a.raw, axes.as_ptr(), axes.len(), keepdims, s.raw)
            },
            "mlx_prod_axes",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn sum_axes(a: &MlxArray, axes: &[i32], keepdims: bool, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_sum_axes)(&mut out, a.raw, axes.as_ptr(), axes.len(), keepdims, s.raw)
            },
            "mlx_sum_axes",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn reshape(a: &MlxArray, shape: &[i32], s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_reshape)(&mut out, a.raw, shape.as_ptr(), shape.len(), s.raw) },
            "mlx_reshape",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn transpose_axes(a: &MlxArray, axes: &[i32], s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_transpose_axes)(&mut out, a.raw, axes.as_ptr(), axes.len(), s.raw)
            },
            "mlx_transpose_axes",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn broadcast_to(a: &MlxArray, shape: &[i32], s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_broadcast_to)(&mut out, a.raw, shape.as_ptr(), shape.len(), s.raw)
            },
            "mlx_broadcast_to",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn slice(
        a: &MlxArray,
        start: &[i32],
        stop: &[i32],
        strides: &[i32],
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_slice)(
                    &mut out,
                    a.raw,
                    start.as_ptr(),
                    start.len(),
                    stop.as_ptr(),
                    stop.len(),
                    strides.as_ptr(),
                    strides.len(),
                    s.raw,
                )
            },
            "mlx_slice",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn slice_update(
        src: &MlxArray,
        update: &MlxArray,
        start: &[i32],
        stop: &[i32],
        strides: &[i32],
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_slice_update)(
                    &mut out,
                    src.raw,
                    update.raw,
                    start.as_ptr(),
                    start.len(),
                    stop.as_ptr(),
                    stop.len(),
                    strides.as_ptr(),
                    strides.len(),
                    s.raw,
                )
            },
            "mlx_slice_update",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn take_axis(a: &MlxArray, indices: &MlxArray, axis: i32, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_take_axis)(&mut out, a.raw, indices.raw, axis, s.raw) },
            "mlx_take_axis",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn concatenate_axis(arrays: &[&MlxArray], axis: i32, s: &Stream) -> Result<MlxArray> {
        let raws: Vec<mlx_array> = arrays.iter().map(|a| a.raw).collect();
        let vec = unsafe { (s.lib.mlx_vector_array_new_data)(raws.as_ptr(), raws.len()) };
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        let rc = unsafe { (s.lib.mlx_concatenate_axis)(&mut out, vec, axis, s.raw) };
        unsafe {
            (s.lib.mlx_vector_array_free)(vec);
        }
        check(rc, "mlx_concatenate_axis")?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn stack_axis(arrays: &[&MlxArray], axis: i32, s: &Stream) -> Result<MlxArray> {
        let raws: Vec<mlx_array> = arrays.iter().map(|a| a.raw).collect();
        let vec = unsafe { (s.lib.mlx_vector_array_new_data)(raws.as_ptr(), raws.len()) };
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        let rc = unsafe { (s.lib.mlx_stack_axis)(&mut out, vec, axis, s.raw) };
        unsafe {
            (s.lib.mlx_vector_array_free)(vec);
        }
        check(rc, "mlx_stack_axis")?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn split(a: &MlxArray, num_splits: i32, axis: i32, s: &Stream) -> Result<Vec<MlxArray>> {
        let mut vec = unsafe { (s.lib.mlx_vector_array_new)() };
        let rc = unsafe { (s.lib.mlx_split)(&mut vec, a.raw, num_splits, axis, s.raw) };
        if rc != 0 {
            unsafe {
                (s.lib.mlx_vector_array_free)(vec);
            }
            check(rc, "mlx_split")?;
            unreachable!();
        }
        let n = unsafe { (s.lib.mlx_vector_array_size)(vec) };
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let mut item = unsafe { (s.lib.mlx_array_new)() };
            let grc = unsafe { (s.lib.mlx_vector_array_get)(&mut item, vec, i) };
            if grc != 0 {
                unsafe {
                    (s.lib.mlx_array_free)(item);
                    (s.lib.mlx_vector_array_free)(vec);
                }
                check(grc, "mlx_vector_array_get")?;
                unreachable!();
            }
            out.push(MlxArray {
                lib: s.lib,
                raw: item,
            });
        }
        unsafe {
            (s.lib.mlx_vector_array_free)(vec);
        }
        Ok(out)
    }

    pub fn squeeze_axes(a: &MlxArray, axes: &[i32], s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe { (s.lib.mlx_squeeze_axes)(&mut out, a.raw, axes.as_ptr(), axes.len(), s.raw) },
            "mlx_squeeze_axes",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn expand_dims_axes(a: &MlxArray, axes: &[i32], s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_expand_dims_axes)(&mut out, a.raw, axes.as_ptr(), axes.len(), s.raw)
            },
            "mlx_expand_dims_axes",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn pad(
        a: &MlxArray,
        axes: &[i32],
        low_pad: &[i32],
        high_pad: &[i32],
        pad_value: &MlxArray,
        mode: &CStr,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_pad)(
                    &mut out,
                    a.raw,
                    axes.as_ptr(),
                    axes.len(),
                    low_pad.as_ptr(),
                    low_pad.len(),
                    high_pad.as_ptr(),
                    high_pad.len(),
                    pad_value.raw,
                    mode.as_ptr(),
                    s.raw,
                )
            },
            "mlx_pad",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn conv1d(
        input: &MlxArray,
        weight: &MlxArray,
        stride: i32,
        padding: i32,
        dilation: i32,
        groups: i32,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_conv1d)(
                    &mut out,
                    input.raw,
                    weight.raw,
                    stride,
                    padding,
                    dilation,
                    groups,
                    s.raw,
                )
            },
            "mlx_conv1d",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn conv2d(
        input: &MlxArray,
        weight: &MlxArray,
        stride: (i32, i32),
        padding: (i32, i32),
        dilation: (i32, i32),
        groups: i32,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        check(
            unsafe {
                (s.lib.mlx_conv2d)(
                    &mut out,
                    input.raw,
                    weight.raw,
                    stride.0,
                    stride.1,
                    padding.0,
                    padding.1,
                    dilation.0,
                    dilation.1,
                    groups,
                    s.raw,
                )
            },
            "mlx_conv2d",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn dequantize_affine(
        w: &MlxArray,
        scales: &MlxArray,
        biases: Option<&MlxArray>,
        group_size: i32,
        bits: i32,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        let b_raw = biases.map_or_else(empty_raw, |b| b.raw);
        let gs = mlx_optional_int {
            value: group_size,
            has_value: true,
        };
        let bt = mlx_optional_int {
            value: bits,
            has_value: true,
        };
        let no_dtype = mlx_optional_dtype {
            value: MlxDtype::Float16,
            has_value: false,
        };
        check(
            unsafe {
                (s.lib.mlx_dequantize)(
                    &mut out,
                    w.raw,
                    scales.raw,
                    b_raw,
                    gs,
                    bt,
                    c"affine".as_ptr(),
                    empty_raw(),
                    no_dtype,
                    s.raw,
                )
            },
            "mlx_dequantize",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn quantized_matmul_affine(
        x: &MlxArray,
        w: &MlxArray,
        scales: &MlxArray,
        biases: Option<&MlxArray>,
        transpose: bool,
        group_size: i32,
        bits: i32,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        let b_raw = biases.map_or_else(empty_raw, |b| b.raw);
        let gs = mlx_optional_int {
            value: group_size,
            has_value: true,
        };
        let bt = mlx_optional_int {
            value: bits,
            has_value: true,
        };
        check(
            unsafe {
                (s.lib.mlx_quantized_matmul)(
                    &mut out,
                    x.raw,
                    w.raw,
                    scales.raw,
                    b_raw,
                    transpose,
                    gs,
                    bt,
                    c"affine".as_ptr(),
                    s.raw,
                )
            },
            "mlx_quantized_matmul",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn rms_norm(
        x: &MlxArray,
        weight: Option<&MlxArray>,
        eps: f32,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        let w_raw = weight.map_or_else(empty_raw, |w| w.raw);
        check(
            unsafe { (s.lib.mlx_fast_rms_norm)(&mut out, x.raw, w_raw, eps, s.raw) },
            "mlx_fast_rms_norm",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn layer_norm(
        x: &MlxArray,
        weight: Option<&MlxArray>,
        bias: Option<&MlxArray>,
        eps: f32,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        let w_raw = weight.map_or_else(empty_raw, |w| w.raw);
        let b_raw = bias.map_or_else(empty_raw, |b| b.raw);
        check(
            unsafe { (s.lib.mlx_fast_layer_norm)(&mut out, x.raw, w_raw, b_raw, eps, s.raw) },
            "mlx_fast_layer_norm",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn rope(
        x: &MlxArray,
        dims: i32,
        traditional: bool,
        base: f32,
        scale: f32,
        offset: i32,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        let opt_base = mlx_optional_float {
            value: base,
            has_value: true,
        };
        check(
            unsafe {
                (s.lib.mlx_fast_rope)(
                    &mut out,
                    x.raw,
                    dims,
                    traditional,
                    opt_base,
                    scale,
                    offset,
                    empty_raw(),
                    s.raw,
                )
            },
            "mlx_fast_rope",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn sdpa(
        queries: &MlxArray,
        keys: &MlxArray,
        values: &MlxArray,
        scale: f32,
        causal: bool,
        s: &Stream,
    ) -> Result<MlxArray> {
        sdpa_masked(queries, keys, values, scale, None, causal, s)
    }

    pub fn sdpa_masked(
        queries: &MlxArray,
        keys: &MlxArray,
        values: &MlxArray,
        scale: f32,
        mask: Option<&MlxArray>,
        causal: bool,
        s: &Stream,
    ) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        let (mode, mask_raw) = if let Some(m) = mask {
            (c"array".as_ptr(), m.raw)
        } else if causal {
            (c"causal".as_ptr(), empty_raw())
        } else {
            (c"".as_ptr(), empty_raw())
        };
        check(
            unsafe {
                (s.lib.mlx_fast_scaled_dot_product_attention)(
                    &mut out,
                    queries.raw,
                    keys.raw,
                    values.raw,
                    scale,
                    mode,
                    mask_raw,
                    empty_raw(),
                    false,
                    s.raw,
                )
            },
            "mlx_fast_scaled_dot_product_attention",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn l2_norm_last_keepdims(a: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut out = unsafe { (s.lib.mlx_array_new)() };
        let axis: [c_int; 1] = [-1];
        check(
            unsafe { (s.lib.mlx_linalg_norm_l2)(&mut out, a.raw, axis.as_ptr(), 1, true, s.raw) },
            "mlx_linalg_norm_l2",
        )?;
        Ok(MlxArray { lib: s.lib, raw: out })
    }

    pub fn clear_cache() -> Result<()> {
        let l = lib()?;
        check(unsafe { (l.mlx_clear_cache)() }, "mlx_clear_cache")
    }

    pub fn reset_peak_memory() -> Result<()> {
        let l = lib()?;
        check(
            unsafe { (l.mlx_reset_peak_memory)() },
            "mlx_reset_peak_memory",
        )
    }

    pub fn active_memory_bytes() -> Result<usize> {
        let l = lib()?;
        let mut v = 0usize;
        check(
            unsafe { (l.mlx_get_active_memory)(&mut v) },
            "mlx_get_active_memory",
        )?;
        Ok(v)
    }

    pub fn peak_memory_bytes() -> Result<usize> {
        let l = lib()?;
        let mut v = 0usize;
        check(
            unsafe { (l.mlx_get_peak_memory)(&mut v) },
            "mlx_get_peak_memory",
        )?;
        Ok(v)
    }

    pub fn cache_memory_bytes() -> Result<usize> {
        let l = lib()?;
        let mut v = 0usize;
        check(
            unsafe { (l.mlx_get_cache_memory)(&mut v) },
            "mlx_get_cache_memory",
        )?;
        Ok(v)
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    #![allow(dead_code)]

    use crate::error::{MlxError, Result};
    use std::collections::HashMap;
    use std::ffi::CStr;
    use std::path::Path;

    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    pub enum MlxDtype {
        Bool,
        UInt8,
        UInt16,
        UInt32,
        UInt64,
        Int8,
        Int16,
        Int32,
        Int64,
        Float16,
        Float32,
        Float64,
        BFloat16,
        Complex64,
    }

    pub struct Stream;

    impl Stream {
        pub fn default_gpu() -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn default_cpu() -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
    }

    #[derive(Clone)]
    pub struct MlxArray;

    impl MlxArray {
        pub fn from_f32(_data: &[f32], _shape: &[i32]) -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn from_i32(_data: &[i32], _shape: &[i32]) -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn from_i64(_data: &[i64], _shape: &[i32]) -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn from_bool(_data: &[bool], _shape: &[i32]) -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn scalar_f32(_val: f32) -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn scalar_i32(_val: i32) -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn scalar_bool(_val: bool) -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn dtype(&self) -> MlxDtype {
            MlxDtype::Float32
        }
        pub fn ndim(&self) -> usize {
            0
        }
        pub fn shape(&self) -> Vec<i32> {
            Vec::new()
        }
        pub fn size(&self) -> usize {
            0
        }
        pub fn eval(&self) -> Result<()> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn eval_many(_arrays: &[&MlxArray]) -> Result<()> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn astype(&self, _dtype: MlxDtype, _s: &Stream) -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn astype_f32(&self, _s: &Stream) -> Result<Self> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn item_f32(&self, _s: &Stream) -> Result<f32> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn to_vec_f32(&self, _s: &Stream) -> Result<Vec<f32>> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn to_vec_i32(&self, _s: &Stream) -> Result<Vec<i32>> {
            Err(MlxError::UnsupportedPlatform)
        }
        pub fn item_i32(&self, _s: &Stream) -> Result<i32> {
            Err(MlxError::UnsupportedPlatform)
        }
    }

    pub fn is_available() -> bool {
        false
    }
    pub fn load_safetensors(_path: &Path, _s: &Stream) -> Result<HashMap<String, MlxArray>> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn load_safetensors_dir(_model_dir: &Path, _s: &Stream) -> Result<HashMap<String, MlxArray>> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn zeros(_shape: &[i32], _dtype: MlxDtype, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn full(_shape: &[i32], _val: &MlxArray, _dtype: MlxDtype, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn arange(_start: f64, _stop: f64, _step: f64, _dtype: MlxDtype, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn add(_a: &MlxArray, _b: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn subtract(_a: &MlxArray, _b: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn multiply(_a: &MlxArray, _b: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn divide(_a: &MlxArray, _b: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
        }
    pub fn maximum(_a: &MlxArray, _b: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn relu(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn matmul(_a: &MlxArray, _b: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn addmm(_c: &MlxArray, _a: &MlxArray, _b: &MlxArray, _alpha: f32, _beta: f32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn sigmoid(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn tanh(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn erf(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn gelu(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn exp(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn log(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn sin(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn cos(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn argmax_axis(_a: &MlxArray, _axis: i32, _keepdims: bool, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn softmax_axis(_a: &MlxArray, _axis: i32, _precise: bool, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn logsumexp_axis(_a: &MlxArray, _axis: i32, _keepdims: bool, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn sqrt(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn rsqrt(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn square(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn equal(_a: &MlxArray, _b: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn where_op(_cond: &MlxArray, _x: &MlxArray, _y: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn mean_axes(_a: &MlxArray, _axes: &[i32], _keepdims: bool, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn mean_axis(_a: &MlxArray, _axis: i32, _keepdims: bool, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn prod_axes(_a: &MlxArray, _axes: &[i32], _keepdims: bool, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn sum_axes(_a: &MlxArray, _axes: &[i32], _keepdims: bool, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn reshape(_a: &MlxArray, _shape: &[i32], _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn transpose_axes(_a: &MlxArray, _axes: &[i32], _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn broadcast_to(_a: &MlxArray, _shape: &[i32], _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn slice(_a: &MlxArray, _start: &[i32], _stop: &[i32], _strides: &[i32], _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn slice_update(_src: &MlxArray, _update: &MlxArray, _start: &[i32], _stop: &[i32], _strides: &[i32], _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn take_axis(_a: &MlxArray, _indices: &MlxArray, _axis: i32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn concatenate_axis(_arrays: &[&MlxArray], _axis: i32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn stack_axis(_arrays: &[&MlxArray], _axis: i32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn split(_a: &MlxArray, _num_splits: i32, _axis: i32, _s: &Stream) -> Result<Vec<MlxArray>> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn squeeze_axes(_a: &MlxArray, _axes: &[i32], _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn expand_dims_axes(_a: &MlxArray, _axes: &[i32], _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn pad(_a: &MlxArray, _axes: &[i32], _low: &[i32], _high: &[i32], _val: &MlxArray, _mode: &CStr, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn conv1d(_input: &MlxArray, _weight: &MlxArray, _stride: i32, _padding: i32, _dilation: i32, _groups: i32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn conv2d(_input: &MlxArray, _weight: &MlxArray, _stride: (i32, i32), _padding: (i32, i32), _dilation: (i32, i32), _groups: i32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn dequantize_affine(_w: &MlxArray, _scales: &MlxArray, _biases: Option<&MlxArray>, _group_size: i32, _bits: i32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn quantized_matmul_affine(_x: &MlxArray, _w: &MlxArray, _scales: &MlxArray, _biases: Option<&MlxArray>, _transpose: bool, _group_size: i32, _bits: i32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn rms_norm(_x: &MlxArray, _weight: Option<&MlxArray>, _eps: f32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn layer_norm(_x: &MlxArray, _weight: Option<&MlxArray>, _bias: Option<&MlxArray>, _eps: f32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn rope(_x: &MlxArray, _dims: i32, _traditional: bool, _base: f32, _scale: f32, _offset: i32, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn sdpa(_queries: &MlxArray, _keys: &MlxArray, _values: &MlxArray, _scale: f32, _causal: bool, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn sdpa_masked(_queries: &MlxArray, _keys: &MlxArray, _values: &MlxArray, _scale: f32, _mask: Option<&MlxArray>, _causal: bool, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn l2_norm_last_keepdims(_a: &MlxArray, _s: &Stream) -> Result<MlxArray> {
        Err(MlxError::UnsupportedPlatform)
    }
    pub fn clear_cache() -> Result<()> {
        Ok(())
    }
    pub fn reset_peak_memory() -> Result<()> {
        Ok(())
    }
    pub fn active_memory_bytes() -> Result<usize> {
        Ok(0)
    }
    pub fn peak_memory_bytes() -> Result<usize> {
        Ok(0)
    }
    pub fn cache_memory_bytes() -> Result<usize> {
        Ok(0)
    }
}

pub use imp::*;
