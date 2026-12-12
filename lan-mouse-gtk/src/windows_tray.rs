use std::{cell::Cell, error::Error, sync::Arc};

use gtk::{glib, prelude::*};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

use crate::window::Window;

pub(super) fn setup(app: &adw::Application, window: &Window) {
    // Resource 1 is the application icon embedded by the root build script.
    let result = Icon::from_resource(1, None)
        .map_err(Box::<dyn Error>::from)
        .and_then(|icon| install(window, icon));
    match result {
        Ok(tray) => {
            let tray = Cell::new(Some(tray));
            app.connect_shutdown(move |_| drop(tray.take()));
        }
        Err(e) => {
            log::warn!("could not create Windows tray icon: {e}");
            window.show_toast("Tray icon unavailable. Closing the window will quit Lan Mouse.");
        }
    }
}

fn install(window: &Window, icon: Icon) -> Result<TrayIcon, Box<dyn Error>> {
    let open = MenuItem::new("Open Lan Mouse", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::with_items(&[&open, &quit])?;
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("Lan Mouse")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;

    // Let GTK finish dispatching the native tray message before touching the window.
    let weak = glib::SendWeakRef::from(window.downgrade());
    let target = weak.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            dispatch(target.clone(), Action::Open);
        }
    }));
    let open_id = open.id().clone();
    let quit_id = quit.id().clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        if event.id == open_id {
            dispatch(weak.clone(), Action::Open);
        } else if event.id == quit_id {
            dispatch(weak.clone(), Action::Quit);
        }
    })));

    // Keep the GTK application and its daemon alive only if we can reopen it.
    window.set_hide_on_close(true);
    Ok(tray)
}

enum Action {
    Open,
    Quit,
}

fn dispatch(window: glib::SendWeakRef<Window>, action: Action) {
    glib::idle_add_once(move || {
        let Some(window) = window.upgrade() else {
            return;
        };
        match action {
            Action::Open => {
                window.unminimize();
                window.present();
            }
            Action::Quit => {
                if let Some(app) = window.application() {
                    app.quit();
                }
            }
        }
    });
}

#[test]
#[ignore = "requires an interactive Windows desktop"]
fn sign_in_stays_in_tray_until_opened_and_can_be_reopened() {
    use gtk::gio;
    use std::time::Duration;

    adw::init().unwrap();
    let app = adw::Application::builder()
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gio::Cancellable::NONE).unwrap();
    gio::resources_register_include!("lan-mouse.gresource").unwrap();
    crate::load_icons();
    let window: Window = glib::Object::builder()
        .property("application", &app)
        .build();
    assert!(
        gtk::IconTheme::for_display(&WidgetExt::display(&window)).has_icon("de.feschber.LanMouse")
    );
    // The GTK test executable has no embedded Windows icon resource.
    let icon = Icon::from_path(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../build-aux/lan-mouse.ico"),
        None,
    )
    .unwrap();
    let _tray = install(&window, icon).unwrap();
    crate::windows_startup::present(&window, true);
    assert!(!window.is_visible());
    let context = glib::MainContext::default();
    context.block_on(glib::timeout_future(Duration::from_millis(400)));
    assert!(!window.is_visible());
    assert!(!window.is_mapped());
    assert_eq!(app.windows().len(), 1);

    dispatch(window.downgrade().into(), Action::Open);
    context.block_on(glib::timeout_future(Duration::from_millis(400)));
    assert!(window.is_visible());
    assert!(window.is_mapped());

    window.close();
    assert!(!window.is_visible());
    assert_eq!(
        app.windows().len(),
        1,
        "closing must keep the application alive"
    );
    dispatch(window.downgrade().into(), Action::Open);
    context.block_on(glib::timeout_future(Duration::from_millis(400)));
    assert!(window.is_visible());
    assert!(window.is_mapped());
    window.destroy();
}
