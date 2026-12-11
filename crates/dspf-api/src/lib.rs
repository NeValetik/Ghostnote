//! Depeche Studio Plugin Format (DSPF) API & SDK.
//!
//! Provides both the raw C-ABI (`ffi`) for cross-language dynamic plugins and a
//! safe Rust SDK (`sdk` + `export_dspf_plugin!`) for building instruments and effects.

pub mod ffi;
pub mod sdk;

pub use ffi::{
    DSPF_ABI_VERSION, DSPF_ENTRY_SYMBOL, DspfCategory, DspfEntryFn, DspfEvent, DspfEventKind,
    DspfHandle, DspfHostInfo, DspfParamInfoC, DspfPluginDescriptor,
};
pub use sdk::{DspfPlugin, ParamSpec, PluginMetadata, midi_to_hz};

/// Export a Rust `DspfPlugin` implementation as a C-ABI DSPF dynamic library.
///
/// # Example
/// ```ignore
/// use dspf_api::*;
///
/// struct MySynth { /* ... */ }
/// impl DspfPlugin for MySynth { /* ... */ }
///
/// export_dspf_plugin!(
///     MySynth,
///     id: c"org.example.my-synth",
///     name: c"My Synth",
///     vendor: c"Example",
///     version: c"0.1.0",
///     category: DspfCategory::Instrument
/// );
/// ```
#[macro_export]
macro_rules! export_dspf_plugin {
    (
        $plugin_ty:ident,
        id: $id:expr,
        name: $name:expr,
        vendor: $vendor:expr,
        version: $version:expr,
        category: $category:expr
    ) => {
        mod __dspf_export {
            use super::$plugin_ty;
            use std::ffi::CString;
            use std::panic::{AssertUnwindSafe, catch_unwind};
            use std::sync::OnceLock;
            #[allow(unused_imports)]
            use $crate::ffi::{
                DSPF_ABI_VERSION, DspfCategory, DspfEvent, DspfHandle, DspfHostInfo,
                DspfParamInfoC, DspfPluginDescriptor,
            };
            use $crate::sdk::DspfPlugin;

            struct PluginWrapper {
                inner: $plugin_ty,
                param_names: Vec<CString>,
                param_units: Vec<CString>,
            }

            extern "C" fn create(sample_rate: f32) -> DspfHandle {
                let res = catch_unwind(|| {
                    let inner = <$plugin_ty as DspfPlugin>::create(sample_rate);
                    let param_names = inner
                        .params()
                        .iter()
                        .map(|p| CString::new(p.name).unwrap_or_default())
                        .collect();
                    let param_units = inner
                        .params()
                        .iter()
                        .map(|p| CString::new(p.unit).unwrap_or_default())
                        .collect();
                    Box::into_raw(Box::new(PluginWrapper {
                        inner,
                        param_names,
                        param_units,
                    })) as DspfHandle
                });
                res.unwrap_or(std::ptr::null_mut())
            }

            extern "C" fn destroy(handle: DspfHandle) {
                if handle.is_null() {
                    return;
                }
                let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
                    drop(Box::from_raw(handle as *mut PluginWrapper));
                }));
            }

            extern "C" fn reset(handle: DspfHandle, sample_rate: f32) {
                if handle.is_null() {
                    return;
                }
                let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
                    let wrapper = &mut *(handle as *mut PluginWrapper);
                    wrapper.inner.reset(sample_rate);
                }));
            }

            extern "C" fn param_count(handle: DspfHandle) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                catch_unwind(AssertUnwindSafe(|| unsafe {
                    let wrapper = &*(handle as *const PluginWrapper);
                    wrapper.inner.params().len() as u32
                }))
                .unwrap_or(0)
            }

            extern "C" fn param_info(
                handle: DspfHandle,
                index: u32,
                out: *mut DspfParamInfoC,
            ) -> bool {
                if handle.is_null() || out.is_null() {
                    return false;
                }
                catch_unwind(AssertUnwindSafe(|| unsafe {
                    let wrapper = &*(handle as *const PluginWrapper);
                    let idx = index as usize;
                    let params = wrapper.inner.params();
                    if idx >= params.len() {
                        return false;
                    }
                    let p = &params[idx];
                    *out = DspfParamInfoC {
                        id: p.id,
                        name: wrapper.param_names[idx].as_ptr(),
                        unit: wrapper.param_units[idx].as_ptr(),
                        min: p.min,
                        max: p.max,
                        default_value: p.default_value,
                    };
                    true
                }))
                .unwrap_or(false)
            }

            extern "C" fn get_param(handle: DspfHandle, id: u32) -> f32 {
                if handle.is_null() {
                    return 0.0;
                }
                catch_unwind(AssertUnwindSafe(|| unsafe {
                    let wrapper = &*(handle as *const PluginWrapper);
                    wrapper.inner.get_param(id)
                }))
                .unwrap_or(0.0)
            }

            extern "C" fn set_param(handle: DspfHandle, id: u32, value: f32) {
                if handle.is_null() {
                    return;
                }
                let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
                    let wrapper = &mut *(handle as *mut PluginWrapper);
                    wrapper.inner.set_param(id, value);
                }));
            }

            extern "C" fn process(
                handle: DspfHandle,
                left: *mut f32,
                right: *mut f32,
                frames: u32,
                events: *const DspfEvent,
                event_count: u32,
                host: *const DspfHostInfo,
            ) {
                if handle.is_null() || left.is_null() || right.is_null() || host.is_null() {
                    return;
                }
                let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
                    let wrapper = &mut *(handle as *mut PluginWrapper);
                    let left_slice = std::slice::from_raw_parts_mut(left, frames as usize);
                    let right_slice = std::slice::from_raw_parts_mut(right, frames as usize);
                    let event_slice = if events.is_null() || event_count == 0 {
                        &[]
                    } else {
                        std::slice::from_raw_parts(events, event_count as usize)
                    };
                    let host_ref = &*host;
                    wrapper
                        .inner
                        .process(left_slice, right_slice, event_slice, host_ref);
                }));
            }

            static DESCRIPTOR: OnceLock<DspfPluginDescriptor> = OnceLock::new();

            #[unsafe(no_mangle)]
            pub extern "C" fn dspf_get_descriptor() -> *const DspfPluginDescriptor {
                DESCRIPTOR.get_or_init(|| DspfPluginDescriptor {
                    abi_version: DSPF_ABI_VERSION,
                    id: ($id).as_ptr(),
                    name: ($name).as_ptr(),
                    vendor: ($vendor).as_ptr(),
                    version: ($version).as_ptr(),
                    category: $category,
                    create,
                    destroy,
                    reset,
                    param_count,
                    param_info,
                    get_param,
                    set_param,
                    process,
                }) as *const DspfPluginDescriptor
            }
        }
    };
}
