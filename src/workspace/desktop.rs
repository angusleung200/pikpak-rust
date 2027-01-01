use serde::{Deserialize, Serialize};
use slint::winit_030::WinitWindowAccessor;
use slint::{LogicalSize, PhysicalPosition};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Geometry {
    width: f64,
    height: f64,
    position: Option<(i32, i32)>,
    maximized: bool,
}

impl Geometry {
    fn valid(&self) -> bool {
        self.width.is_finite()
            && self.height.is_finite()
            && (400.0..=16384.0).contains(&self.width)
            && (300.0..=16384.0).contains(&self.height)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    windows: BTreeMap<String, Geometry>,
}

enum Command {
    Save(Settings),
    Stop,
}
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) enum Action {
    Show,
    Hide,
    Quit,
    Available(bool),
}
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum Update {
    Loaded(Settings),
    Tray(Action),
}

#[derive(PartialEq)]
enum Startup {
    Loading,
    WaitingForWindow,
    Ready,
}

pub(super) struct Desktop {
    settings: Settings,
    commands: mpsc::Sender<Command>,
    incoming: mpsc::Receiver<Update>,
    worker: Option<thread::JoinHandle<()>>,
    sampled: Instant,
    startup: Startup,
    pub available: bool,
    hidden: bool,
}

impl Desktop {
    pub fn start(path: PathBuf) -> Self {
        let (commands, requests) = mpsc::channel();
        let (output, incoming) = mpsc::channel();
        let worker = thread::spawn(move || {
            let settings = std::fs::read(&path)
                .ok()
                .and_then(|data| serde_json::from_slice(&data).ok())
                .unwrap_or_default();
            let _ = output.send(Update::Loaded(settings));
            #[cfg(all(target_os = "linux", not(test)))]
            linux::run(&path, requests, output);
            #[cfg(any(not(target_os = "linux"), test))]
            while let Ok(command) = requests.recv() {
                match command {
                    Command::Save(settings) => save(&path, &settings),
                    Command::Stop => break,
                }
            }
        });
        Self {
            settings: Settings::default(),
            commands,
            incoming,
            worker: Some(worker),
            sampled: Instant::now(),
            startup: Startup::Loading,
            available: false,
            hidden: false,
        }
    }

    pub fn poll(&mut self, window: &slint::Window) -> Vec<Action> {
        let mut actions = Vec::new();
        while let Ok(update) = self.incoming.try_recv() {
            match update {
                Update::Loaded(settings) => {
                    self.settings = settings;
                    self.startup = Startup::WaitingForWindow;
                }
                Update::Tray(Action::Available(available)) => {
                    self.available = available;
                    if !available && self.hidden {
                        self.show(window);
                    }
                }
                Update::Tray(action) => actions.push(action),
            }
        }
        // The settings thread can finish before Slint creates its native window.
        if self.startup == Startup::WaitingForWindow
            && window.is_visible()
            && window
                .with_winit_window(|native| native.is_visible() != Some(false))
                .unwrap_or(false)
        {
            self.restore("workspace", window);
            self.startup = Startup::Ready;
            self.sampled = Instant::now();
        }
        if self.startup == Startup::Ready
            && !self.hidden
            && self.sampled.elapsed() >= Duration::from_millis(500)
        {
            self.capture("workspace", window);
            self.sampled = Instant::now();
        }
        actions
    }

    pub fn restore(&self, name: &str, window: &slint::Window) {
        let Some(geometry) = self.settings.windows.get(name).filter(|g| g.valid()) else {
            return;
        };
        let bounds = window.with_winit_window(|native| {
            let monitors: Vec<_> = native.available_monitors().collect();
            let monitor = geometry
                .position
                .and_then(|(x, y)| {
                    monitors.iter().find(|m| {
                        let p = m.position();
                        let s = m.size();
                        (x as i64) < p.x as i64 + s.width as i64
                            && (y as i64) < p.y as i64 + s.height as i64
                            && x as i64 + 80 > p.x as i64
                            && y as i64 + 40 > p.y as i64
                    })
                })
                .or_else(|| monitors.first());
            let (max_width, max_height) = monitor
                .map(|m| {
                    let size = m.size().to_logical::<f64>(m.scale_factor());
                    (size.width, size.height)
                })
                .unwrap_or((16384.0, 16384.0));
            let position = geometry.position.zip(monitor).map(|((x, y), monitor)| {
                let p = monitor.position();
                let s = monitor.size();
                let x = (x as i64).clamp(p.x as i64, p.x as i64 + s.width.saturating_sub(80) as i64)
                    as i32;
                let y = (y as i64)
                    .clamp(p.y as i64, p.y as i64 + s.height.saturating_sub(40) as i64)
                    as i32;
                PhysicalPosition::new(x, y)
            });
            (max_width, max_height, position)
        });
        let (max_width, max_height, position) = bounds.unwrap_or((16384., 16384., None));
        window.set_size(LogicalSize::new(
            geometry.width.min(max_width) as f32,
            geometry.height.min(max_height) as f32,
        ));
        if let Some(position) = position {
            window.set_position(position);
        }
        window.set_maximized(geometry.maximized);
    }

    pub fn capture(&mut self, name: &str, window: &slint::Window) {
        if self.startup != Startup::Ready {
            return;
        }
        let previous = self.settings.windows.get(name).cloned().unwrap_or_default();
        let geometry = window
            .with_winit_window(|native| {
                if native.is_minimized() == Some(true) || native.fullscreen().is_some() {
                    return None;
                }
                let maximized = native.is_maximized();
                let mut geometry = previous.clone();
                geometry.maximized = maximized;
                if !maximized {
                    let size = native.inner_size().to_logical::<f64>(native.scale_factor());
                    geometry.width = size.width;
                    geometry.height = size.height;
                    geometry.position = native.outer_position().ok().map(|p| (p.x, p.y));
                }
                geometry.valid().then_some(geometry)
            })
            .flatten();
        if let Some(geometry) = geometry
            && geometry != previous
        {
            self.settings.windows.insert(name.into(), geometry);
            let _ = self.commands.send(Command::Save(self.settings.clone()));
        }
    }

    pub fn hide(&mut self, window: &slint::Window) -> bool {
        if !self.available {
            return false;
        }
        self.capture("workspace", window);
        if window.hide().is_ok() {
            self.hidden = true;
            return true;
        }
        false
    }

    pub fn show(&mut self, window: &slint::Window) {
        if self.hidden && window.show().is_ok() {
            self.hidden = false;
            self.restore("workspace", window);
        }
        window.set_minimized(false);
        window.with_winit_window(|native| {
            native.focus_window();
            if !native.has_focus() {
                native.request_user_attention(Some(
                    slint::winit_030::winit::window::UserAttentionType::Informational,
                ));
            }
        });
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn save(path: &std::path::Path, settings: &Settings) {
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec(settings)
        && std::fs::write(&temporary, bytes).is_ok()
    {
        let _ = std::fs::rename(&temporary, path);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use gio::glib::{self, variant::ToVariant};
    use std::{cell::Cell, rc::Rc};
    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    const WATCHER_PATH: &str = "/StatusNotifierWatcher";
    const ITEM: &str = "/StatusNotifierItem";
    const MENU: &str = "/MenuBar";
    const XML: &str = r#"<node>
    <interface name="org.kde.StatusNotifierItem">
      <property name="Category" type="s" access="read"/><property name="Id" type="s" access="read"/>
      <property name="Title" type="s" access="read"/><property name="Status" type="s" access="read"/>
      <property name="WindowId" type="u" access="read"/><property name="IconName" type="s" access="read"/>
      <property name="IconPixmap" type="a(iiay)" access="read"/><property name="ItemIsMenu" type="b" access="read"/>
      <property name="Menu" type="o" access="read"/>
      <method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
      <method name="SecondaryActivate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
      <method name="ContextMenu"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
      <method name="Scroll"><arg type="i" direction="in"/><arg type="s" direction="in"/></method>
    </interface>
    <interface name="com.canonical.dbusmenu">
      <signal name="LayoutUpdated"><arg type="u"/><arg type="i"/></signal>
      <property name="Version" type="u" access="read"/><property name="TextDirection" type="s" access="read"/>
      <property name="Status" type="s" access="read"/><property name="IconThemePath" type="as" access="read"/>
      <method name="GetLayout"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/><arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/></method>
      <method name="GetGroupProperties"><arg type="ai" direction="in"/><arg type="as" direction="in"/><arg type="a(ia{sv})" direction="out"/></method>
      <method name="GetProperty"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
      <method name="Event"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="in"/><arg type="u" direction="in"/></method>
      <method name="EventGroup"><arg type="a(isvu)" direction="in"/><arg type="ai" direction="out"/></method>
      <method name="AboutToShow"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
      <method name="AboutToShowGroup"><arg type="ai" direction="in"/><arg type="ai" direction="out"/><arg type="ai" direction="out"/></method>
    </interface></node>"#;

    fn properties(id: i32) -> BTreeMap<String, glib::Variant> {
        if id == 0 {
            return BTreeMap::from([("children-display".into(), "submenu".to_variant())]);
        }
        let label = match id {
            1 => tr!("Show PikPak Rust"),
            2 => tr!("Hide to tray"),
            3 => tr!("Quit"),
            _ => "",
        };
        BTreeMap::from([
            ("label".into(), label.to_variant()),
            ("enabled".into(), true.to_variant()),
            ("visible".into(), true.to_variant()),
        ])
    }
    fn layout(parent: i32) -> glib::Variant {
        let children: Vec<glib::Variant> = if parent == 0 {
            (1..=3)
                .map(|id| (id, properties(id), Vec::<glib::Variant>::new()).to_variant())
                .collect()
        } else {
            Vec::new()
        };
        (parent, properties(parent), children).to_variant()
    }
    fn event(id: i32, name: &str, output: &mpsc::Sender<Update>) {
        if name != "clicked" {
            return;
        }
        let action = match id {
            1 => Action::Show,
            2 => Action::Hide,
            3 => Action::Quit,
            _ => return,
        };
        let _ = output.send(Update::Tray(action));
    }
    fn connect(
        output: mpsc::Sender<Update>,
        revision: Rc<Cell<u32>>,
    ) -> Result<gio::DBusConnection, glib::Error> {
        let address =
            gio::dbus_address_get_for_bus_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let connection = gio::DBusConnection::for_address_sync(
            &address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            gio::Cancellable::NONE,
        )?;
        connection.set_exit_on_close(false);
        let info = gio::DBusNodeInfo::for_xml(XML)?;
        let icon = image::load_from_memory(include_bytes!("../../assets/pikpak.png"))
            .ok()
            .map(|image| {
                let rgba = image.thumbnail(64, 64).to_rgba8();
                let bytes: Vec<u8> = rgba
                    .pixels()
                    .flat_map(|p| [p[3], p[0], p[1], p[2]])
                    .collect();
                vec![(rgba.width() as i32, rgba.height() as i32, bytes)]
            })
            .unwrap_or_default()
            .to_variant();
        let item_output = output.clone();
        connection
            .register_object(
                ITEM,
                &info.lookup_interface("org.kde.StatusNotifierItem").unwrap(),
            )
            .property(move |_, _, _, _, name| match name {
                "Category" => "ApplicationStatus".to_variant(),
                "Id" => "pikpak-rust".to_variant(),
                "Title" => "PikPak Rust".to_variant(),
                "Status" => "Active".to_variant(),
                "WindowId" => 0u32.to_variant(),
                "IconName" => "".to_variant(),
                "IconPixmap" => icon.clone(),
                "ItemIsMenu" => false.to_variant(),
                "Menu" => glib::variant::ObjectPath::try_from(MENU)
                    .unwrap()
                    .to_variant(),
                _ => "".to_variant(),
            })
            .method_call(move |_, _, _, _, method, _, invocation| {
                if matches!(method, "Activate" | "SecondaryActivate" | "ContextMenu") {
                    let _ = item_output.send(Update::Tray(Action::Show));
                }
                invocation.return_value(None);
            })
            .build()?;
        connection
            .register_object(
                MENU,
                &info.lookup_interface("com.canonical.dbusmenu").unwrap(),
            )
            .property(|_, _, _, _, name| match name {
                "Version" => 3u32.to_variant(),
                "TextDirection" => "ltr".to_variant(),
                "Status" => "normal".to_variant(),
                _ => Vec::<String>::new().to_variant(),
            })
            .method_call(move |_, _, _, _, method, params, invocation| {
                let reply = match method {
                    "GetLayout" => glib::Variant::tuple_from_iter([
                        revision.get().to_variant(),
                        layout(params.child_get(0)),
                    ]),
                    "GetGroupProperties" => {
                        let ids: Vec<i32> = params.child_get(0);
                        (ids.into_iter()
                            .map(|id| (id, properties(id)))
                            .collect::<Vec<_>>(),)
                            .to_variant()
                    }
                    "GetProperty" => {
                        let id: i32 = params.child_get(0);
                        let name: String = params.child_get(1);
                        (properties(id)
                            .remove(&name)
                            .unwrap_or_else(|| "".to_variant()),)
                            .to_variant()
                    }
                    "AboutToShow" => (false,).to_variant(),
                    "AboutToShowGroup" => (Vec::<i32>::new(), Vec::<i32>::new()).to_variant(),
                    "Event" => {
                        event(params.child_get(0), &params.child_get::<String>(1), &output);
                        ().to_variant()
                    }
                    "EventGroup" => {
                        let events: Vec<(i32, String, glib::Variant, u32)> = params.child_get(0);
                        for (id, name, _, _) in events {
                            event(id, &name, &output);
                        }
                        (Vec::<i32>::new(),).to_variant()
                    }
                    _ => ().to_variant(),
                };
                invocation.return_value(Some(&reply));
            })
            .build()?;
        Ok(connection)
    }
    fn host(connection: &gio::DBusConnection) -> Option<String> {
        let owner = connection
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "GetNameOwner",
                Some(&(WATCHER,).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                500,
                gio::Cancellable::NONE,
            )
            .ok()?
            .child_get::<String>(0);
        let reply = connection
            .call_sync(
                Some(&owner),
                WATCHER_PATH,
                "org.freedesktop.DBus.Properties",
                "Get",
                Some(&(WATCHER, "IsStatusNotifierHostRegistered").to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                500,
                gio::Cancellable::NONE,
            )
            .ok()?;
        reply
            .child_get::<glib::Variant>(0)
            .get::<bool>()
            .filter(|present| *present)
            .map(|_| owner)
    }
    pub fn run(
        path: &std::path::Path,
        requests: mpsc::Receiver<Command>,
        output: mpsc::Sender<Update>,
    ) {
        let context = glib::MainContext::new();
        let _ = context.with_thread_default(|| {
            let revision = Rc::new(Cell::new(1));
            let mut language = crate::i18n::Language::current();
            let connection = connect(output.clone(), revision.clone()).ok();
            let mut owner = None;
            let mut checked = Instant::now() - Duration::from_secs(5);
            loop {
                while context.pending() {
                    context.iteration(false);
                }
                // Tray hosts cache menu labels until the layout revision changes.
                let current = crate::i18n::Language::current();
                if current != language
                    && let Some(bus) = &connection
                {
                    language = current;
                    revision.set(revision.get().wrapping_add(1));
                    let _ = bus.emit_signal(
                        None,
                        MENU,
                        "com.canonical.dbusmenu",
                        "LayoutUpdated",
                        Some(&(revision.get(), 0i32).to_variant()),
                    );
                }
                if checked.elapsed() >= Duration::from_secs(1) {
                    let current = connection.as_ref().and_then(host);
                    if current != owner {
                        let available =
                            if let (Some(connection), Some(owner)) = (&connection, &current) {
                                connection
                                    .call_sync(
                                        Some(owner),
                                        WATCHER_PATH,
                                        WATCHER,
                                        "RegisterStatusNotifierItem",
                                        Some(&(ITEM,).to_variant()),
                                        None,
                                        gio::DBusCallFlags::NONE,
                                        500,
                                        gio::Cancellable::NONE,
                                    )
                                    .is_ok()
                            } else {
                                false
                            };
                        let _ = output.send(Update::Tray(Action::Available(available)));
                        if available {
                            owner = current;
                        } else {
                            owner = None;
                        }
                    }
                    checked = Instant::now();
                }
                match requests.recv_timeout(Duration::from_millis(25)) {
                    Ok(Command::Save(settings)) => save(path, &settings),
                    Ok(Command::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        });
    }

    #[test]
    #[ignore = "run only with dbus-run-session and PIKPAK_TEST_PRIVATE_DBUS=1"]
    fn private_bus_registers_menu_actions_and_reports_host_loss() {
        assert_eq!(
            std::env::var("PIKPAK_TEST_PRIVATE_DBUS").as_deref(),
            Ok("1")
        );
        let context = glib::MainContext::new();
        context.with_thread_default(|| {
            let address = gio::dbus_address_get_for_bus_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
            let watcher = gio::DBusConnection::for_address_sync(&address, gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION, None, gio::Cancellable::NONE).unwrap();
            watcher.set_exit_on_close(false);
            watcher.call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName", Some(&(WATCHER, 0u32).to_variant()), None, gio::DBusCallFlags::NONE, 500, gio::Cancellable::NONE).unwrap();
            let info = gio::DBusNodeInfo::for_xml(r#"<node><interface name="org.kde.StatusNotifierWatcher"><property name="IsStatusNotifierHostRegistered" type="b" access="read"/><method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method></interface></node>"#).unwrap();
            let (registered, registrations) = mpsc::channel();
            watcher.register_object(WATCHER_PATH, &info.lookup_interface(WATCHER).unwrap())
                .property(|_,_,_,_,_| true.to_variant())
                .method_call(move |_,sender,_,_,_,params,invocation| {
                    registered.send((sender.unwrap().to_owned(),params.child_get::<String>(0))).unwrap();
                    invocation.return_value(None);
                }).build().unwrap();
            let directory = std::env::temp_dir().join(format!("pikpak-tray-test-{}", std::process::id()));
            let (commands, requests) = mpsc::channel();
            let (output, updates) = mpsc::channel();
            let worker = thread::spawn(move || run(&directory.join("desktop.json"), requests, output));
            let deadline = Instant::now() + Duration::from_secs(5);
            let (name,path) = loop {
                while context.pending() { context.iteration(false); }
                if let Ok(registered) = registrations.try_recv() { break registered; }
                assert!(Instant::now() < deadline, "tray did not register");
                thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(path, ITEM);
            let available = updates.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(matches!(available,Update::Tray(Action::Available(true))));
            let reply = watcher.call_sync(Some(&name), MENU, "com.canonical.dbusmenu", "GetLayout", Some(&(0i32,-1i32,Vec::<String>::new()).to_variant()), None, gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE).unwrap();
            assert_eq!(reply.type_().as_str(), "(u(ia{sv}av))");
            for (id,expected) in [(1,Action::Show),(2,Action::Hide),(3,Action::Quit)] {
                watcher.call_sync(Some(&name), MENU, "com.canonical.dbusmenu", "Event", Some(&(id,"clicked",0i32.to_variant(),0u32).to_variant()), None, gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE).unwrap();
                let Update::Tray(actual) = updates.recv_timeout(Duration::from_secs(1)).unwrap() else { panic!("unexpected update") };
                assert_eq!(actual,expected);
            }
            watcher.call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus", "ReleaseName", Some(&(WATCHER,).to_variant()), None, gio::DBusCallFlags::NONE, 500, gio::Cancellable::NONE).unwrap();
            assert!(matches!(updates.recv_timeout(Duration::from_secs(3)).unwrap(),Update::Tray(Action::Available(false))));
            commands.send(Command::Stop).unwrap();
            worker.join().unwrap();
        }).unwrap();
    }

    #[test]
    fn menu_wire_types_and_actions_match_the_desktop_contract() {
        assert_eq!(layout(0).type_().as_str(), "(ia{sv}av)");
        assert_eq!(layout(0).child_value(2).n_children(), 3);
        let (output, incoming) = mpsc::channel();
        event(2, "hovered", &output);
        assert!(incoming.try_recv().is_err());
        event(2, "clicked", &output);
        assert!(matches!(
            incoming.recv().unwrap(),
            Update::Tray(Action::Hide)
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_geometry_is_ignored_and_names_are_independent() {
        let mut settings = Settings::default();
        settings.windows.insert(
            "workspace".into(),
            Geometry {
                width: 1330.,
                height: 780.,
                position: Some((-1200, 30)),
                maximized: true,
            },
        );
        settings.windows.insert(
            "player".into(),
            Geometry {
                width: 900.,
                height: 600.,
                ..Geometry::default()
            },
        );
        let decoded: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert!(decoded.windows["workspace"].valid());
        assert_eq!(decoded.windows["player"].width, 900.);
        for width in [0., -1., f64::NAN, f64::INFINITY, 100000.] {
            assert!(
                !Geometry {
                    width,
                    height: 600.,
                    ..Geometry::default()
                }
                .valid()
            );
        }
        assert!(
            serde_json::from_str::<Settings>("{}")
                .unwrap()
                .windows
                .is_empty()
        );
    }
}
