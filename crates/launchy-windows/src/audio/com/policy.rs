use std::ffi::c_void;

use windows::{
    Win32::{
        Foundation::E_INVALIDARG,
        Media::Audio::{ERole, eConsole, eMultimedia},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, Result},
};

use super::Role;

const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[cfg(test)]
thread_local! {
    static WRITE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[repr(transparent)]
#[derive(Clone)]
pub(super) struct Policy(IUnknown);

// SAFETY: Policy retains a COM reference with IUnknown semantics. CoCreateInstance requests
// exactly this IID, whose vtable layout is documented in docs/audio.md.
unsafe impl Interface for Policy {
    type Vtable = PolicyVtable;
    const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
}

#[repr(C)]
pub(super) struct PolicyVtable {
    base: IUnknown_Vtbl,
    unused: [*const c_void; 10],
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    set_endpoint_visibility: *const c_void,
}

const _: () = assert!(
    std::mem::offset_of!(PolicyVtable, set_default_endpoint)
        == 13 * std::mem::size_of::<*const c_void>()
);

impl Policy {
    pub(super) fn activate() -> Result<Self> {
        // SAFETY: callers have an active COM apartment. Only the matching IID is requested.
        unsafe { CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_INPROC_SERVER) }
    }

    pub(super) fn set_default(&self, role: Role, id: &str) -> Result<()> {
        self.set_default_raw(native_role(role), id)
    }

    fn set_default_raw(&self, role: ERole, id: &str) -> Result<()> {
        if id.contains('\0') {
            return Err(E_INVALIDARG.into());
        }
        let id: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        #[cfg(test)]
        WRITE_CALLS.set(WRITE_CALLS.get() + 1);
        // SAFETY: the live pointer implements this exact IID. The buffer is null-terminated
        // and stays alive through the call. The caller supplied a valid native role.
        unsafe {
            (self.vtable().set_default_endpoint)(self.as_raw(), PCWSTR(id.as_ptr()), role).ok()
        }
    }

    #[cfg(test)]
    pub(super) fn restore_test_role(&self, role: ERole, id: &str) -> Result<()> {
        self.set_default_raw(role, id)
    }

    #[cfg(test)]
    pub(super) fn test_write_calls() -> usize {
        WRITE_CALLS.get()
    }
}

pub(super) fn native_role(role: Role) -> ERole {
    match role {
        Role::Console => eConsole,
        Role::Multimedia => eMultimedia,
    }
}
