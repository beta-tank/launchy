use std::marker::PhantomData;
use std::rc::Rc;

use launchy_core::{Audio, Change, Code, Endpoint, Failure, Flow};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::{
            CLASS_E_CLASSNOTAVAILABLE, CO_E_DLLNOTFOUND, E_ACCESSDENIED, E_NOINTERFACE, E_NOTIMPL,
            E_UNEXPECTED, ERROR_CALL_NOT_IMPLEMENTED, ERROR_NOT_FOUND, ERROR_NOT_SUPPORTED,
            ERROR_SERVICE_DEPENDENCY_FAIL, ERROR_SERVICE_DISABLED, ERROR_SERVICE_NOT_ACTIVE,
            REGDB_E_CLASSNOTREG, REGDB_E_IIDNOTREG,
        },
        Media::Audio::{
            AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING, DEVICE_STATE_ACTIVE,
            EDataFlow, ERole, Endpoints::IAudioEndpointVolume, IMMDevice, IMMDeviceEnumerator,
            MMDeviceEnumerator, eCapture, eRender,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize, STGM_READ,
            StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
        },
    },
    core::{HRESULT, HSTRING, PWSTR},
};

use super::switch::{Backend, Role, set_device};

mod policy;
use policy::{Policy, native_role};

/// Core Audio adapter. Call on a worker thread; COM objects are scoped to a single call.
#[derive(Default)]
pub struct WindowsAudio;

impl Audio for WindowsAudio {
    fn endpoints(&mut self, flow: Flow) -> Result<Vec<Endpoint>, Failure> {
        Ok(ComAudio::open()?.list(flow)?)
    }

    fn set(&mut self, flow: Flow, id: &str, volume_percent: Option<u8>) -> Result<Change, Failure> {
        set_device(
            &mut ComAudio::open()?,
            flow,
            id,
            volume_percent,
            std::thread::sleep,
        )
    }
}

struct Apartment(PhantomData<Rc<()>>);

impl Apartment {
    fn enter() -> Result<Self, ComFailure> {
        // SAFETY: the reserved parameter is null; this thread owns any initialization.
        check(
            Step::Read("Initialize COM"),
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok(),
        )?;
        // S_OK and S_FALSE both require a matching CoUninitialize.
        Ok(Self(PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: `enter` recorded success and this guard cannot move to another thread.
        unsafe { CoUninitialize() };
    }
}

struct ComAudio {
    enumerator: IMMDeviceEnumerator,
    policy: Option<Policy>,
    // Fields drop in declaration order; release both COM objects before uninitializing.
    _apartment: Apartment,
}

impl ComAudio {
    fn open() -> Result<Self, ComFailure> {
        let apartment = Apartment::enter()?;
        // SAFETY: COM is initialized and MMDeviceEnumerator exposes IMMDeviceEnumerator.
        let enumerator = check(Step::Read("Activate MMDevice"), unsafe {
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)
        })?;
        Ok(Self {
            enumerator,
            policy: None,
            _apartment: apartment,
        })
    }

    fn list(&self, flow: Flow) -> Result<Vec<Endpoint>, ComFailure> {
        self.active(flow, true)
    }

    fn active(&self, flow: Flow, with_labels: bool) -> Result<Vec<Endpoint>, ComFailure> {
        // SAFETY: the enumerator belongs to this initialized apartment; both arguments are valid.
        let devices = check(Step::Read("Enumerate active audio devices"), unsafe {
            self.enumerator
                .EnumAudioEndpoints(native_flow(flow), DEVICE_STATE_ACTIVE)
        })?;
        // SAFETY: the collection is a valid COM interface local to the apartment.
        let count = check(Step::Read("Count active audio devices"), unsafe {
            devices.GetCount()
        })?;
        (0..count)
            .map(|index| {
                // SAFETY: index is in the reported range and the collection is still alive.
                let device = check(Step::Read("Read an active audio device"), unsafe {
                    devices.Item(index)
                })?;
                super::switch::active_endpoint(endpoint_id(&device)?, with_labels, || {
                    friendly_name(&device)
                })
            })
            .collect()
    }

    fn read_default(&self, flow: Flow, role: ERole) -> Result<Option<String>, ComFailure> {
        // SAFETY: the enumerator is live in this apartment and role/flow are valid values.
        match unsafe {
            self.enumerator
                .GetDefaultAudioEndpoint(native_flow(flow), role)
        } {
            Ok(device) => endpoint_id(&device).map(Some),
            Err(error) if error.code() == NO_ENDPOINT => Ok(None),
            Err(error) => Err(ComFailure::new(
                Step::Read("Read the default audio device"),
                error.code(),
            )),
        }
    }
}

impl Backend for ComAudio {
    fn endpoints(&mut self, flow: Flow) -> Result<Vec<Endpoint>, Failure> {
        Ok(self.active(flow, false)?)
    }

    fn default_id(&mut self, flow: Flow, role: Role) -> Result<Option<String>, Failure> {
        Ok(self.read_default(flow, native_role(role))?)
    }

    fn prepare_write(&mut self) -> Result<(), Failure> {
        self.policy = Some(check(Step::ActivatePolicy, Policy::activate())?);
        Ok(())
    }

    fn write_default(&mut self, role: Role, id: &str) -> Result<(), Failure> {
        let policy = self
            .policy
            .as_ref()
            .expect("prepare_write must succeed first");
        Ok(check(Step::Write, policy.set_default(role, id))?)
    }

    fn set_volume(&mut self, id: &str, target: f32) -> Result<Change, Failure> {
        // SAFETY: the ID matched an active endpoint and HSTRING keeps it terminated for the call.
        let device = check(Step::Volume("Open the selected audio device"), unsafe {
            self.enumerator.GetDevice(&HSTRING::from(id))
        })?;
        // SAFETY: the device is live in this apartment; IAudioEndpointVolume needs no parameters.
        let volume: IAudioEndpointVolume =
            check(Step::Volume("Open device volume controls"), unsafe {
                device.Activate(CLSCTX_INPROC_SERVER, None)
            })?;
        // SAFETY: the interface stays alive in this apartment for both volume calls.
        let current = check(Step::Volume("Read device volume"), unsafe {
            volume.GetMasterVolumeLevelScalar()
        })?;
        if (current - target).abs() <= f32::EPSILON {
            return Ok(Change::AlreadySatisfied);
        }
        // SAFETY: the profile validates 0–100%; the optional event context may be null.
        check(Step::Volume("Set device volume"), unsafe {
            volume.SetMasterVolumeLevelScalar(target, std::ptr::null())
        })?;
        Ok(Change::Done)
    }
}

fn native_flow(flow: Flow) -> EDataFlow {
    match flow {
        Flow::Playback => eRender,
        Flow::Recording => eCapture,
    }
}

fn endpoint_id(device: &IMMDevice) -> Result<String, ComFailure> {
    let step = Step::Read("Read the audio device ID");
    // SAFETY: the device is live and GetId transfers a CoTaskMemAlloc string to the caller.
    let id = TaskString(check(step, unsafe { device.GetId() })?);
    if id.0.is_null() {
        return Err(ComFailure::new(step, E_UNEXPECTED));
    }
    // SAFETY: GetId succeeded and returned a live, null-terminated UTF-16 buffer.
    let value = unsafe { id.0.to_string() }.map_err(|_| ComFailure::new(step, E_UNEXPECTED))?;
    if value.is_empty() {
        return Err(ComFailure::new(step, E_UNEXPECTED));
    }
    Ok(value)
}

fn friendly_name(device: &IMMDevice) -> Result<String, ComFailure> {
    // SAFETY: the device is live and Windows accepts STGM_READ for this store.
    let store = check(Step::Read("Open audio device properties"), unsafe {
        device.OpenPropertyStore(STGM_READ)
    })?;
    let step = Step::Read("Read the audio device name");
    // SAFETY: the store is live and PKEY_Device_FriendlyName is a valid property key.
    let mut value = check(step, unsafe { store.GetValue(&PKEY_Device_FriendlyName) })?;
    // SAFETY: value is an initialized PROPVARIANT from GetValue. The conversion produces
    // an independent CoTaskMemAlloc string, even after clearing the PROPVARIANT.
    let name = check(step, unsafe { PropVariantToStringAlloc(&value) }).map(TaskString);
    // SAFETY: clear the initialized PROPVARIANT exactly once, including on conversion failure.
    let cleared = check(Step::Read("Release audio device properties"), unsafe {
        PropVariantClear(&mut value)
    });
    let name = name?;
    cleared?;
    if name.0.is_null() {
        return Err(ComFailure::new(step, E_UNEXPECTED));
    }
    // SAFETY: the conversion returned a live, null-terminated UTF-16 buffer.
    Ok(String::from_utf16_lossy(unsafe { name.0.as_wide() }))
}

struct TaskString(PWSTR);

impl Drop for TaskString {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns a task-allocated string, or null (a no-op).
        unsafe { CoTaskMemFree(Some(self.0.as_ptr().cast())) };
    }
}

const NO_ENDPOINT: HRESULT = HRESULT::from_win32(ERROR_NOT_FOUND.0);
const NOT_IMPLEMENTED: HRESULT = HRESULT::from_win32(ERROR_CALL_NOT_IMPLEMENTED.0);
const NOT_SUPPORTED: HRESULT = HRESULT::from_win32(ERROR_NOT_SUPPORTED.0);
const SERVICE_DISABLED: HRESULT = HRESULT::from_win32(ERROR_SERVICE_DISABLED.0);
const SERVICE_NOT_ACTIVE: HRESULT = HRESULT::from_win32(ERROR_SERVICE_NOT_ACTIVE.0);
const SERVICE_DEPENDENCY_FAIL: HRESULT = HRESULT::from_win32(ERROR_SERVICE_DEPENDENCY_FAIL.0);
// HRESULT_FROM_WIN32(RPC_S_SERVER_UNAVAILABLE); no Win32_System_Rpc dependency needed.
const RPC_SERVER_UNAVAILABLE: HRESULT = HRESULT::from_win32(1722);

#[derive(Clone, Copy, Debug)]
enum Step {
    Read(&'static str),
    ActivatePolicy,
    Write,
    Volume(&'static str),
}

#[derive(Debug)]
struct ComFailure {
    step: Step,
    hr: HRESULT,
}

impl ComFailure {
    fn new(step: Step, hr: HRESULT) -> Self {
        Self { step, hr }
    }

    fn service_unavailable(&self) -> bool {
        matches!(
            self.hr,
            AUDCLNT_E_SERVICE_NOT_RUNNING
                | SERVICE_DISABLED
                | SERVICE_NOT_ACTIVE
                | SERVICE_DEPENDENCY_FAIL
                | RPC_SERVER_UNAVAILABLE
        )
    }
}

impl From<ComFailure> for Failure {
    fn from(error: ComFailure) -> Self {
        let operation = match error.step {
            Step::Read(operation) | Step::Volume(operation) => operation,
            Step::ActivatePolicy => "Activate the audio policy interface",
            Step::Write => "Set the default audio device",
        };
        let (code, advice) = match (error.step, error.hr) {
            (_, E_ACCESSDENIED) => (Code::AccessDenied, "Windows denied access."),
            (
                Step::ActivatePolicy,
                E_NOINTERFACE
                | REGDB_E_CLASSNOTREG
                | REGDB_E_IIDNOTREG
                | CLASS_E_CLASSNOTAVAILABLE
                | CO_E_DLLNOTFOUND,
            )
            | (Step::ActivatePolicy | Step::Write, E_NOTIMPL | NOT_IMPLEMENTED | NOT_SUPPORTED) => {
                (
                    Code::Unsupported,
                    "Changing audio defaults is not supported by this Windows installation.",
                )
            }
            (Step::Volume(_), E_NOINTERFACE | E_NOTIMPL | NOT_IMPLEMENTED | NOT_SUPPORTED) => (
                Code::Unsupported,
                "This device does not support volume control. Leave the volume field empty or choose another device.",
            ),
            (Step::Write | Step::Volume(_), NO_ENDPOINT | AUDCLNT_E_DEVICE_INVALIDATED) => (
                Code::DeviceUnavailable,
                "Reconnect the selected device or choose another device.",
            ),
            _ if error.service_unavailable() => (
                Code::AudioService,
                "The Windows audio service is unavailable.",
            ),
            _ => (
                Code::AudioService,
                "Check Windows sound settings and try again.",
            ),
        };
        Failure::new(
            code,
            format!(
                "{operation} failed (HRESULT 0x{:08X}). {advice}",
                error.hr.0 as u32
            ),
        )
    }
}

fn check<T>(step: Step, result: windows::core::Result<T>) -> Result<T, ComFailure> {
    result.map_err(|error| ComFailure::new(step, error.code()))
}

#[cfg(test)]
#[path = "../../tests/audio/windows.rs"]
mod windows_tests;
