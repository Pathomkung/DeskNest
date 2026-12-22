//! DesktopBackground command, hosted out of process by Windows COM Surrogate.
#![allow(non_snake_case)]
use std::{
    ffi::{c_void, OsString},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    process::Command,
};
use windows::{
    core::{
        implement, w, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT, HSTRING, PCWSTR, PWSTR,
    },
    Win32::{
        Foundation::*,
        System::{Com::*, LibraryLoader::*},
        UI::Shell::*,
    },
};
const CLSID: GUID = GUID::from_u128(0xf7f5779f_db1a_4acd_b500_eb0751349902);

fn app_path() -> Result<PathBuf> {
    unsafe {
        let mut module = HMODULE::default();
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(DllGetClassObject as *const () as *const u16),
            &mut module,
        )?;
        let mut buffer = vec![0u16; 32768];
        let n = GetModuleFileNameW(Some(module), &mut buffer) as usize;
        if n == 0 || n >= buffer.len() {
            return Err(E_FAIL.into());
        }
        Ok(PathBuf::from(OsString::from_wide(&buffer[..n])).with_file_name("DeskNest.exe"))
    }
}
#[implement(IExplorerCommand)]
struct NewGroup;
impl IExplorerCommand_Impl for NewGroup_Impl {
    fn GetTitle(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        unsafe { SHStrDupW(w!("สร้างกลุ่มใหม่ (DeskNest)")) }
    }
    fn GetIcon(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        unsafe { SHStrDupW(&HSTRING::from(format!("{},0", app_path()?.display()))) }
    }
    fn GetToolTip(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }
    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(CLSID)
    }
    fn GetState(&self, _: Ref<IShellItemArray>, _: BOOL) -> Result<u32> {
        Ok(ECS_ENABLED.0 as u32)
    }
    fn Invoke(&self, _: Ref<IShellItemArray>, _: Ref<IBindCtx>) -> Result<()> {
        let exe = app_path()?;
        Command::new(&exe)
            .arg("--new-group")
            .spawn()
            .map_err(|_| windows::core::Error::from(E_FAIL))?;
        Ok(())
    }
    fn GetFlags(&self) -> Result<u32> {
        Ok(ECF_DEFAULT.0 as u32)
    }
    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        Err(E_NOTIMPL.into())
    }
}
#[implement(IClassFactory)]
struct Factory;
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            *out = std::ptr::null_mut();
        }
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let command: IExplorerCommand = NewGroup.into();
        unsafe { command.query(iid, out).ok() }
    }
    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}
/// # Safety
/// COM supplies two valid GUID pointers and a writable interface slot.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if class.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    *out = std::ptr::null_mut();
    if *class != CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory.into();
    factory.query(iid, out)
}
#[test]
fn command_factory() {
    unsafe {
        let mut raw = std::ptr::null_mut();
        DllGetClassObject(&CLSID, &IClassFactory::IID, &mut raw)
            .ok()
            .unwrap();
        let factory = IClassFactory::from_raw(raw);
        let cmd: IExplorerCommand = factory.CreateInstance(None).unwrap();
        assert_eq!(cmd.GetCanonicalName().unwrap(), CLSID);
        let title = cmd.GetTitle(None).unwrap();
        assert_eq!(title.to_string().unwrap(), "สร้างกลุ่มใหม่ (DeskNest)");
        CoTaskMemFree(Some(title.as_ptr().cast()));
    }
}
