//! GTK-facing controller for the settings model.
//!
//! A `glib::Object` so pages and the window can bind to `dirty` and subscribe
//! to `changed` / `bulk-changed` / `toast` signals. The model itself stays in
//! `miuni-settings-core` and has no GTK dependency.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;

use gettextrs::gettext;
use glib::Properties;
use glib::subclass::prelude::*;
use gtk::prelude::*;
use gtk::{gio, glib};

use miuni_config::{Config, Issue};

use crate::platform;
use miuni_settings_core::settings::SettingsModel;
use miuni_settings_core::value::Value;

#[derive(Clone, Debug)]
pub(crate) struct UndoEntry {
    path: String,
    previous: Value,
}

mod imp {
    use super::*;

    #[derive(Properties, Default)]
    #[properties(wrapper_type = super::SettingsController)]
    pub struct SettingsController {
        #[property(get, set)]
        pub dirty: Cell<bool>,
        pub model: RefCell<Option<SettingsModel>>,
        pub(crate) undo: RefCell<Vec<UndoEntry>>,
        pub reset_snapshot: RefCell<Option<Config>>,
        pub cancellable: gio::Cancellable,
        pub saving: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SettingsController {
        const NAME: &'static str = "MiuniSettingsController";
        type Type = super::SettingsController;
    }

    impl ObjectImpl for SettingsController {
        fn properties() -> &'static [glib::ParamSpec] {
            Self::derived_properties()
        }

        fn set_property(&self, id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            self.derived_set_property(id, value, pspec);
        }

        fn property(&self, id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            self.derived_property(id, pspec)
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.cancellable.connect_cancelled(|_| {});
        }

        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    glib::subclass::Signal::builder("changed")
                        .param_types([String::static_type()])
                        .build(),
                    glib::subclass::Signal::builder("bulk-changed").build(),
                    glib::subclass::Signal::builder("toast")
                        .param_types([String::static_type(), bool::static_type()])
                        .build(),
                    glib::subclass::Signal::builder("saved")
                        .param_types([bool::static_type()])
                        .build(),
                ]
            })
        }
    }
}

glib::wrapper! {
    pub struct SettingsController(ObjectSubclass<imp::SettingsController>);
}

impl SettingsController {
    pub fn new(model: SettingsModel) -> Self {
        let controller: Self = glib::Object::builder().build();
        controller.imp().model.replace(Some(model));
        controller
    }

    fn with_model<T>(&self, function: impl FnOnce(&SettingsModel) -> T) -> Option<T> {
        self.imp().model.borrow().as_ref().map(function)
    }

    fn with_model_mut<T>(&self, function: impl FnOnce(&mut SettingsModel) -> T) -> Option<T> {
        self.imp().model.borrow_mut().as_mut().map(function)
    }

    pub fn get(&self, path: &str) -> Option<Value> {
        self.with_model(|model| model.get(path)).flatten()
    }

    pub fn get_bool(&self, path: &str) -> bool {
        self.get(path)
            .and_then(|value| value.as_bool().ok())
            .unwrap_or(false)
    }

    pub fn get_integer(&self, path: &str) -> i64 {
        self.get(path)
            .and_then(|value| value.as_integer().ok())
            .unwrap_or(0)
    }

    pub fn get_float(&self, path: &str) -> f64 {
        self.get(path)
            .and_then(|value| value.as_float().ok())
            .unwrap_or(0.0)
    }

    /// Numeric value regardless of whether the schema declares an integer or
    /// a float. Spin rows use this so integers keep their default.
    pub fn get_number(&self, path: &str) -> f64 {
        match self.get(path) {
            Some(Value::Integer(value)) => value as f64,
            Some(Value::Float(value)) => value,
            _ => 0.0,
        }
    }

    pub fn get_text(&self, path: &str) -> String {
        self.get(path)
            .and_then(|value| value.as_text().map(str::to_owned).ok())
            .unwrap_or_default()
    }

    pub fn get_list(&self, path: &str) -> Vec<String> {
        self.get(path)
            .and_then(|value| value.as_list().map(<[String]>::to_vec).ok())
            .unwrap_or_default()
    }

    fn refresh_dirty(&self) {
        let dirty = self.with_model(SettingsModel::is_dirty).unwrap_or(false);
        self.set_dirty(dirty);
    }

    pub fn toast(&self, message: impl AsRef<str>, undo: bool) {
        self.emit_by_name::<()>("toast", &[&message.as_ref().to_owned(), &undo]);
    }

    /// Set an option, recording it for Ctrl+Z.
    pub fn set_value(&self, path: &str, value: Value) -> bool {
        let Some(previous) = self.get(path) else {
            self.toast(gettext("未知的配置项"), false);
            return false;
        };
        if previous == value {
            return true;
        }
        let result = self.with_model_mut(|model| model.set(path, value));
        let Some(result) = result else {
            return false;
        };
        match result {
            Ok(()) => {
                self.imp().reset_snapshot.borrow_mut().take();
                {
                    let mut undo = self.imp().undo.borrow_mut();
                    undo.push(UndoEntry {
                        path: path.to_owned(),
                        previous,
                    });
                    if undo.len() > 100 {
                        undo.remove(0);
                    }
                }
                self.refresh_dirty();
                self.emit_by_name::<()>("changed", &[&path.to_owned()]);
                true
            }
            Err(message) => {
                self.toast(message, false);
                false
            }
        }
    }

    pub fn set_bool(&self, path: &str, value: bool) -> bool {
        self.set_value(path, Value::Bool(value))
    }

    pub fn set_integer(&self, path: &str, value: i64) -> bool {
        self.set_value(path, Value::Integer(value))
    }

    pub fn set_float(&self, path: &str, value: f64) -> bool {
        self.set_value(path, Value::Float(value))
    }

    pub fn set_text(&self, path: &str, value: impl Into<String>) -> bool {
        self.set_value(path, Value::Text(value.into()))
    }

    pub fn set_list(&self, path: &str, value: Vec<String>) -> bool {
        self.set_value(path, Value::List(value))
    }

    pub fn undo(&self) -> bool {
        if let Some(snapshot) = self.imp().reset_snapshot.borrow_mut().take() {
            self.with_model_mut(|model| model.restore(snapshot));
            self.refresh_dirty();
            self.emit_by_name::<()>("bulk-changed", &[]);
            self.toast(gettext("已撤销恢复默认值"), false);
            return true;
        }
        let entry = self.imp().undo.borrow_mut().pop();
        let Some(entry) = entry else {
            self.toast(gettext("没有可撤销的操作"), false);
            return false;
        };
        let applied = self.with_model_mut(|model| model.set(&entry.path, entry.previous.clone()));
        if let Some(Err(message)) = applied {
            self.toast(message, false);
            return false;
        }
        self.refresh_dirty();
        self.emit_by_name::<()>("bulk-changed", &[]);
        self.toast(gettext("已撤销"), false);
        true
    }

    pub fn reset_to_defaults(&self) {
        let snapshot = self.with_model(SettingsModel::snapshot);
        let Some(snapshot) = snapshot else {
            return;
        };
        self.imp().reset_snapshot.replace(Some(snapshot));
        self.imp().undo.borrow_mut().clear();
        self.with_model_mut(SettingsModel::reset_to_defaults);
        self.refresh_dirty();
        self.emit_by_name::<()>("bulk-changed", &[]);
        self.toast(gettext("已恢复默认值；保存后生效"), true);
    }

    /// Re-read the file. Returns the number of parse issues.
    pub fn reload(&self) -> usize {
        let outcome = self.with_model_mut(|model| {
            let (_, issues) = model.reload();
            (issues.len(), issues)
        });
        self.imp().undo.borrow_mut().clear();
        self.imp().reset_snapshot.borrow_mut().take();
        self.refresh_dirty();
        self.emit_by_name::<()>("bulk-changed", &[]);
        match outcome {
            Some((0, _)) => {
                self.toast(gettext("已重新载入配置"), false);
                0
            }
            Some((count, issues)) => {
                let first = issues
                    .first()
                    .map(|issue| format!("{}: {}", issue.path, issue.message))
                    .unwrap_or_default();
                self.toast(
                    format!(
                        "{} {count} {}: {first}",
                        gettext("已载入，但有"),
                        gettext("个问题")
                    ),
                    false,
                );
                count
            }
            None => 0,
        }
    }

    /// Persist the model on a worker thread; the result arrives via a toast.
    /// Returns whether a write was actually started.
    pub fn save_async(&self) -> bool {
        if self.imp().saving.get() {
            self.toast(gettext("正在保存"), false);
            return false;
        }
        let issues = self.validate();
        if !issues.is_empty() {
            let first = issues
                .first()
                .map(|issue| format!("{}: {}", issue.path, issue.message))
                .unwrap_or_default();
            self.toast(format!("{}: {first}", gettext("配置有误，未保存")), false);
            return false;
        }
        let Some((path, text)) =
            self.with_model(|model| (model.path().to_path_buf(), model.to_toml()))
        else {
            return false;
        };
        self.imp().saving.set(true);
        let cancellable = self.imp().cancellable.clone();
        let (sender, receiver) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = platform::files::write_atomic(&path, &text, &cancellable);
            let _ = sender.send_blocking(result);
        });
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            if let Ok(result) = receiver.recv().await {
                if let Some(controller) = weak.upgrade() {
                    controller.finish_save(result);
                }
            }
        });
        true
    }

    fn finish_save(&self, result: Result<(), String>) {
        self.imp().saving.set(false);
        match result {
            Ok(()) => {
                self.with_model_mut(SettingsModel::mark_saved);
                self.refresh_dirty();
                self.emit_by_name::<()>("saved", &[&true]);
                self.toast(gettext("已保存；Miuni 会在下次按键时热重载"), false);
            }
            Err(message) => {
                self.emit_by_name::<()>("saved", &[&false]);
                self.toast(format!("{}: {message}", gettext("保存失败")), false);
            }
        }
    }

    pub fn saving(&self) -> bool {
        self.imp().saving.get()
    }

    pub fn validate(&self) -> Vec<Issue> {
        self.with_model(SettingsModel::validate).unwrap_or_default()
    }

    pub fn load_issue_count(&self) -> usize {
        self.with_model(|model| model.load_issues().len())
            .unwrap_or(0)
    }

    pub fn path(&self) -> String {
        self.with_model(|model| model.path().display().to_string())
            .unwrap_or_default()
    }

    pub fn file_exists(&self) -> bool {
        self.with_model(SettingsModel::file_exists).unwrap_or(false)
    }

    pub fn snapshot(&self) -> Option<Config> {
        self.with_model(SettingsModel::snapshot)
    }

    pub fn to_toml(&self) -> String {
        self.with_model(|model| model.to_toml()).unwrap_or_default()
    }

    /// Typed wrappers for custom signals. `glib::wrapper!` cannot generate
    /// `connect_*` helpers for runtime-declared signals, so bind them here with
    /// a weak self reference (no cycle).
    pub fn connect_changed<F: Fn(&Self, &str) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        let weak = self.downgrade();
        self.connect_local("changed", false, move |values| {
            if let Some(this) = weak.upgrade() {
                if let Some(path) = values.get(1).and_then(|value| value.get::<String>().ok()) {
                    f(&this, &path);
                }
            }
            None
        })
    }

    pub fn connect_bulk_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        let weak = self.downgrade();
        self.connect_local("bulk-changed", false, move |_| {
            if let Some(this) = weak.upgrade() {
                f(&this);
            }
            None
        })
    }

    pub fn connect_toast<F: Fn(&Self, &str, bool) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        let weak = self.downgrade();
        self.connect_local("toast", false, move |values| {
            if let Some(this) = weak.upgrade() {
                let message = values
                    .get(1)
                    .and_then(|value| value.get::<String>().ok())
                    .unwrap_or_default();
                let undo = values
                    .get(2)
                    .and_then(|value| value.get::<bool>().ok())
                    .unwrap_or(false);
                f(&this, &message, undo);
            }
            None
        })
    }

    /// Emitted after a background write finishes, with `true` on success.
    pub fn connect_saved<F: Fn(&Self, bool) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        let weak = self.downgrade();
        self.connect_local("saved", false, move |values| {
            if let Some(this) = weak.upgrade() {
                let success = values
                    .get(1)
                    .and_then(|value| value.get::<bool>().ok())
                    .unwrap_or(false);
                f(&this, success);
            }
            None
        })
    }

    pub fn cancel_all(&self) {
        self.imp().cancellable.cancel();
    }

    pub fn cancellable(&self) -> gio::Cancellable {
        self.imp().cancellable.clone()
    }

    /// Run a blocking job off the main thread and deliver its result on the
    /// main context. The job receives the shared cancellable.
    pub fn run_background<T, F>(&self, job: F, on_done: impl FnOnce(T) + 'static)
    where
        T: Send + 'static,
        F: FnOnce(gio::Cancellable) -> T + Send + 'static,
    {
        let cancellable = self.cancellable();
        let worker_cancellable = cancellable.clone();
        let (sender, receiver) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = job(worker_cancellable);
            let _ = sender.send_blocking(result);
        });
        glib::spawn_future_local(async move {
            if let Ok(result) = receiver.recv().await {
                if !cancellable.is_cancelled() {
                    on_done(result);
                }
            }
        });
    }
}

/// Shared UI context handed to every page.
#[derive(Clone)]
pub struct AppContext {
    pub controller: SettingsController,
}

impl AppContext {
    pub fn new(controller: SettingsController) -> Rc<Self> {
        Rc::new(Self { controller })
    }

    pub fn toast(&self, message: impl AsRef<str>) {
        self.controller.toast(message, false);
    }

    pub fn toast_undo(&self, message: impl AsRef<str>) {
        self.controller.toast(message, true);
    }
}
