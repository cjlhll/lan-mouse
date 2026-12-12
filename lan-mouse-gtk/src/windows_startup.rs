mod task;

use std::{cell::Cell, env, mem::size_of, process, rc::Rc};

use adw::{prelude::*, subclass::prelude::ObjectSubclassIsExt};
use gtk::{gio, glib};
use lan_mouse_ipc::windows_preferences::Preference;
use windows::{
    Win32::{
        Foundation::{CloseHandle, E_ACCESSDENIED, E_FAIL, ERROR_CANCELLED, WAIT_OBJECT_0},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetConsoleWindow},
            Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        },
        UI::{
            Shell::{IsUserAnAdmin, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL},
        },
    },
    core::{Error, HSTRING, PCWSTR, Result, w},
};

use crate::window::Window;
use task::{Mode, Task, user_sid};

const SET_STARTUP: &str = "--configure-windows-startup";

fn with_com<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let result = f();
    unsafe { CoUninitialize() };
    result
}

// Only launch this binary. The elevated helper accepts a fixed mode and the
// caller's SID, never a program path, command line or task definition.
fn elevate(params: Option<&str>) -> Result<()> {
    let exe = HSTRING::from(env::current_exe()?.as_os_str());
    let args = HSTRING::from(params.unwrap_or_default());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: if params.is_some() {
            SEE_MASK_NOCLOSEPROCESS
        } else {
            0
        },
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info)?;
        if params.is_some() {
            let mut status = 1;
            let succeeded = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0
                && GetExitCodeProcess(info.hProcess, &mut status).is_ok()
                && status == 0;
            CloseHandle(info.hProcess)?;
            if !succeeded {
                return Err(Error::new(
                    E_FAIL,
                    "Could not update sign-in settings for this account",
                ));
            }
        }
    }
    Ok(())
}

fn configure(sid: &str, mode: &str) -> Result<()> {
    if !unsafe { IsUserAnAdmin() }.as_bool() || sid != user_sid()? {
        return Err(E_ACCESSDENIED.into());
    }
    let mode = match mode {
        "off" => Mode::Off,
        "standard" => Mode::Standard,
        "admin" => Mode::Administrator,
        _ => return Err(E_FAIL.into()),
    };
    Task::open(sid)?.set(mode)
}

fn set_mode(mode: Mode) -> Result<()> {
    let sid = user_sid()?;
    let task = Task::open(&sid)?;
    if unsafe { IsUserAnAdmin() }.as_bool()
        || (mode != Mode::Administrator && task.mode()? != Mode::Administrator)
    {
        return task.set(mode);
    }
    let option = match mode {
        Mode::Off => "off",
        Mode::Standard => "standard",
        Mode::Administrator => "admin",
    };
    elevate(Some(&format!("{SET_STARTUP} {sid} {option}")))
}

/// Handle Windows launches before parsing the config or spawning the daemon.
/// Returns true if the application has already been launched by the shell.
pub fn prepare() -> bool {
    // A GUI subsystem binary has no console when launched from Explorer.
    // Attach to an existing terminal for CLI output without allocating one.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [flag, sid, mode] if flag == SET_STARTUP => {
            let result = with_com(|| configure(&sid.to_string_lossy(), &mode.to_string_lossy()));
            if let Err(e) = result {
                eprintln!("{e}");
                process::exit(1);
            }
            return true;
        }
        [] => (),
        _ => return false,
    }
    // CLI commands, explicit arguments and the scheduled task keep their
    // original token. In particular a UAC cancellation must not cause a loop.
    if Preference::ElevateOnLaunch.enabled() && !unsafe { IsUserAnAdmin() }.as_bool() {
        match with_com(|| elevate(None)) {
            Ok(()) => return true,
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => (),
            Err(e) => report_error(&e.to_string()),
        }
    }
    false
}

pub fn report_error(message: &str) {
    if unsafe { GetConsoleWindow() }.is_invalid() && env::args_os().len() == 1 {
        unsafe {
            let _ = MessageBoxW(None, &HSTRING::from(message), w!("Lan Mouse"), MB_ICONERROR);
        }
    }
}

pub(super) fn present(window: &Window, minimized: bool) {
    setup(window);
    // Existing sign-in tasks pass --minimized. Never map the window at sign-in
    // unless tray installation failed and the user would have no way back in.
    if !minimized || !window.hides_on_close() {
        window.present();
    }
}

fn add_switch(window: &Window, preference: Preference, title: &str, subtitle: &str) {
    let switch = gtk::Switch::builder()
        .valign(gtk::Align::Center)
        .active(preference.enabled())
        .build();
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .activatable_widget(&switch)
        .build();
    row.add_suffix(&switch);
    window.imp().general_group.add(&row);
    let weak = window.downgrade();
    switch.connect_state_set(move |_, enabled| {
        if let Err(e) = preference.set(enabled) {
            if let Some(window) = weak.upgrade() {
                window.show_toast(&format!("Could not save preference: {e}"));
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
}

fn setup(window: &Window) {
    add_switch(
        window,
        Preference::F13AsPrintScreen,
        "Use incoming F13 as Print Screen",
        "For Mac keyboards that send F13 when you press PrtSc",
    );
    add_switch(
        window,
        Preference::ElevateOnLaunch,
        "Request administrator rights on double-click",
        "Applies the next time you open Lan Mouse manually",
    );

    let row = adw::ComboRow::builder()
        .title("Start in the system tray at sign-in")
        .subtitle("For this Windows account only")
        .model(&gtk::StringList::new(&["Off", "Standard", "Administrator"]))
        .sensitive(false)
        .build();
    window.imp().general_group.add(&row);
    let weak = window.downgrade();
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(|| with_com(|| Task::open(&user_sid()?)?.mode())).await;
        let Ok(Ok(current)) = result else {
            log::warn!("could not read sign-in task: {result:?}");
            row.set_subtitle("Windows Task Scheduler is unavailable");
            return;
        };
        row.set_selected(current as u32);
        let saved = Rc::new(Cell::new(current));
        row.set_sensitive(true);
        row.connect_selected_notify(move |row| {
            if !row.is_sensitive() {
                return;
            }
            let mode = match row.selected() {
                1 => Mode::Standard,
                2 => Mode::Administrator,
                _ => Mode::Off,
            };
            row.set_sensitive(false);
            let row = row.clone();
            let weak = weak.clone();
            let saved = saved.clone();
            glib::spawn_future_local(async move {
                let result = gio::spawn_blocking(move || with_com(|| set_mode(mode))).await;
                match result {
                    Ok(Ok(())) => saved.set(mode),
                    failure => {
                        log::warn!("could not update sign-in task: {failure:?}");
                        if let Some(window) = weak.upgrade() {
                            let message = match failure {
                                Ok(Err(e)) if e.code() == ERROR_CANCELLED.to_hresult() => {
                                    "Sign-in settings unchanged"
                                }
                                _ => {
                                    "Could not update sign-in settings. Check account permissions."
                                }
                            };
                            window.show_toast(message);
                        }
                        row.set_selected(saved.get() as u32);
                    }
                }
                row.set_sensitive(true);
            });
        });
    });
}
