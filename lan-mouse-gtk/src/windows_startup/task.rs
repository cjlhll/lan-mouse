use std::{env, mem::size_of, os::windows::ffi::OsStrExt};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HANDLE, HLOCAL, LocalFree, VARIANT_FALSE},
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, SECURITY_MAX_SID_SIZE,
            TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            TaskScheduler::*,
            Threading::{GetCurrentProcess, OpenProcessToken},
            Variant::VARIANT,
        },
    },
    core::{BSTR, Interface, PWSTR, Result},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Off,
    Standard,
    Administrator,
}

// Use the token SID for both the logon trigger and the task principal. Account
// names can change and a UAC prompt may accept a different user's credentials.
pub(super) fn user_sid() -> Result<String> {
    #[repr(C)]
    struct User {
        token: TOKEN_USER,
        sid: [u8; SECURITY_MAX_SID_SIZE as usize],
    }

    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let mut user = User {
            token: TOKEN_USER::default(),
            sid: [0; SECURITY_MAX_SID_SIZE as usize],
        };
        let result = GetTokenInformation(
            token,
            TokenUser,
            Some((&raw mut user).cast()),
            size_of::<User>() as u32,
            &mut 0,
        );
        CloseHandle(token)?;
        result?;
        let mut sid = PWSTR::null();
        ConvertSidToStringSidW(user.token.User.Sid, &mut sid)?;
        let text = sid.to_string();
        LocalFree(Some(HLOCAL(sid.0.cast())));
        Ok(text?)
    }
}

pub(super) struct Task {
    service: ITaskService,
    folder: ITaskFolder,
    name: BSTR,
    sid: BSTR,
}

impl Task {
    pub(super) fn open(sid: &str) -> Result<Self> {
        unsafe {
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            service.Connect(&empty, &empty, &empty, &empty)?;
            let folder = service.GetFolder(&BSTR::from("\\"))?;
            Ok(Self {
                service,
                folder,
                name: BSTR::from(format!("Lan Mouse - {sid}")),
                sid: sid.into(),
            })
        }
    }

    pub(super) fn mode(&self) -> Result<Mode> {
        unsafe {
            let task = match self.folder.GetTask(&self.name) {
                Ok(task) => task,
                Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(Mode::Off),
                Err(e) => return Err(e),
            };
            if !task.Enabled()?.as_bool() {
                return Ok(Mode::Off);
            }
            let mut level = TASK_RUNLEVEL_LUA;
            task.Definition()?.Principal()?.RunLevel(&mut level)?;
            Ok(if level == TASK_RUNLEVEL_HIGHEST {
                Mode::Administrator
            } else {
                Mode::Standard
            })
        }
    }

    fn definition(&self, level: TASK_RUNLEVEL_TYPE) -> Result<ITaskDefinition> {
        unsafe {
            let task = self.service.NewTask(0)?;
            let principal = task.Principal()?;
            principal.SetUserId(&self.sid)?;
            principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            principal.SetRunLevel(level)?;
            let trigger: ILogonTrigger = task.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast()?;
            trigger.SetUserId(&self.sid)?;

            // The scheduler defaults to AC power only and a three-day time limit.
            let settings = task.Settings()?;
            settings.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
            settings.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
            settings.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
            settings.SetAllowDemandStart(VARIANT_FALSE)?;

            let action: IExecAction = task.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            let exe = env::current_exe()?;
            action.SetPath(&BSTR::from_wide(
                &exe.as_os_str().encode_wide().collect::<Vec<_>>(),
            ))?;
            action.SetArguments(&BSTR::from("--minimized"))?;
            Ok(task)
        }
    }

    pub(super) fn set(&self, mode: Mode) -> Result<()> {
        unsafe {
            let task = match mode {
                Mode::Off => return self.folder.DeleteTask(&self.name, 0),
                Mode::Standard => self.definition(TASK_RUNLEVEL_LUA)?,
                Mode::Administrator => self.definition(TASK_RUNLEVEL_HIGHEST)?,
            };
            let empty = VARIANT::default();
            self.folder.RegisterTaskDefinition(
                &self.name,
                &task,
                TASK_CREATE_OR_UPDATE.0,
                &empty,
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &empty,
            )?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_definitions_use_the_current_user_and_minimized_gui() -> Result<()> {
        super::super::with_com(|| {
            let sid = user_sid()?;
            assert!(sid.starts_with("S-1-"));
            let task = Task::open(&sid)?;
            // Inspect in-memory definitions only. Never register a test task.
            for level in [TASK_RUNLEVEL_LUA, TASK_RUNLEVEL_HIGHEST] {
                let definition = task.definition(level)?;
                unsafe {
                    let mut actual_level = TASK_RUNLEVEL_TYPE::default();
                    let mut text = BSTR::new();
                    let principal = definition.Principal()?;
                    principal.RunLevel(&mut actual_level)?;
                    assert_eq!(actual_level, level);
                    // The COM getters can resolve a SID to an account name.
                    definition.XmlText(&mut text)?;
                    let xml = text.to_string();
                    assert!(xml.contains("<LogonTrigger>"));
                    assert_eq!(xml.matches(&format!("<UserId>{sid}</UserId>")).count(), 2);
                    let action: IExecAction = definition.Actions()?.get_Item(1)?.cast()?;
                    let mut text = BSTR::new();
                    action.Path(&mut text)?;
                    assert_eq!(text.to_string(), env::current_exe()?.to_string_lossy());
                    let mut text = BSTR::new();
                    action.Arguments(&mut text)?;
                    assert_eq!(text.to_string(), "--minimized");
                }
            }
            Ok(())
        })
    }
}
