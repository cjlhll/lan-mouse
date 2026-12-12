//! Per-user Windows preferences shared by the GUI and daemon.
use windows::{
    Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW,
    },
    core::{PCWSTR, Result, w},
};

const KEY: PCWSTR = w!("Software\\Lan Mouse");

#[derive(Clone, Copy)]
pub enum Preference {
    ElevateOnLaunch,
    F13AsPrintScreen,
}

impl Preference {
    fn name(self) -> PCWSTR {
        match self {
            Self::ElevateOnLaunch => w!("ElevateOnLaunch"),
            Self::F13AsPrintScreen => w!("F13AsPrintScreen"),
        }
    }

    pub fn enabled(self) -> bool {
        let mut value = 0u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                KEY,
                self.name(),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&mut 4),
            )
        };
        status.is_ok() && value == 1
    }

    pub fn set(self, enabled: bool) -> Result<()> {
        let value = u32::from(enabled);
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                self.name(),
                REG_DWORD.0,
                Some((&raw const value).cast()),
                4,
            )
            .ok()
        }
    }
}
