//! The plugin's side of a window on macOS and Linux: the same calls, whatever the format.

use std::ffi::c_void;

use vst3::ComPtr;
use vst3::Steinberg::Vst::IEditControllerTrait;
use vst3::Steinberg::{FIDString, IPlugFrame, IPlugView, IPlugViewTrait, ViewRect, kResultOk, kResultTrue};

use crate::EditorHandle;
use crate::vst2::Vst2Editor;

#[cfg(target_os = "macos")]
const PLATFORM: FIDString = vst3::Steinberg::kPlatformTypeNSView;
#[cfg(target_os = "linux")]
const PLATFORM: FIDString = vst3::Steinberg::kPlatformTypeX11EmbedWindowID;

pub enum PluginView {
    Vst3 { view: ComPtr<IPlugView>, resizable: bool },
    Vst2(Vst2Editor),
}

impl PluginView {
    pub fn create(handle: &EditorHandle) -> Result<Self, String> {
        match handle {
            EditorHandle::Vst3(ed) => unsafe {
                let ctrl = ed.controller.as_ref().ok_or("This plugin has no editor")?;
                let view = ComPtr::from_raw(ctrl.createView(c"editor".as_ptr())).ok_or("This plugin has no editor")?;
                if view.isPlatformTypeSupported(PLATFORM) != kResultTrue {
                    return Err("This plugin's window doesn't work on this system".into());
                }
                let resizable = view.canResize() == kResultTrue;
                Ok(Self::Vst3 { view, resizable })
            },
            EditorHandle::Vst2(ed) if ed.has_editor => Ok(Self::Vst2(ed.clone_handle())),
            _ => Err("This plugin has no editor".into()),
        }
    }

    pub fn resizable(&self) -> bool {
        matches!(self, Self::Vst3 { resizable: true, .. })
    }

    /// Width and height, in the units of the system's windows.
    pub fn size(&self) -> Option<(i32, i32)> {
        match self {
            Self::Vst3 { view, .. } => {
                let mut r = ViewRect { left: 0, top: 0, right: 0, bottom: 0 };
                let ok = unsafe { view.getSize(&mut r) } == kResultOk;
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                (ok && w > 0 && h > 0).then_some((w, h))
            }
            Self::Vst2(ed) => ed.size(),
        }
    }

    /// Puts the plugin's view into `parent`. `frame` is where a VST3 plugin asks for another size.
    pub fn attach(&self, parent: *mut c_void, frame: *mut IPlugFrame) -> Result<(), String> {
        match self {
            Self::Vst3 { view, .. } => unsafe {
                view.setFrame(frame);
                if view.attached(parent, PLATFORM) != kResultOk {
                    view.setFrame(std::ptr::null_mut());
                    return Err("The plugin's window failed to open".into());
                }
            },
            Self::Vst2(ed) => ed.open(parent),
        }
        Ok(())
    }

    /// The window was given another size, by the user or by the system.
    pub fn follow(&self, width: i32, height: i32) {
        let Self::Vst3 { view, resizable: true } = self else { return };
        if self.size() == Some((width, height)) {
            return;
        }
        let mut r = ViewRect { left: 0, top: 0, right: width, bottom: height };
        unsafe {
            // The plugin may round the size to what it supports.
            view.checkSizeConstraint(&mut r);
            view.onSize(&mut r);
        }
    }

    /// VST2 plugins draw when the host tells them to.
    pub fn idle(&self) {
        if let Self::Vst2(ed) = self {
            ed.idle();
        }
    }

    /// Takes the view out of its window, which must still exist.
    pub fn detach(&self) {
        match self {
            // In this order: a plugin may still need the frame to clean up.
            Self::Vst3 { view, .. } => unsafe {
                view.removed();
                view.setFrame(std::ptr::null_mut());
            },
            Self::Vst2(ed) => ed.close(),
        }
    }
}
