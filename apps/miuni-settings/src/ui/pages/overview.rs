//! Overview: session, protocol and configuration health.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, glib};

use miuni_config::Status;

use crate::platform;
use crate::ui::config_preview::ConfigPreview;
use crate::ui::controller::{AppContext, SettingsController};
use crate::ui::page::SettingsPage;
use miuni_settings_core::diagnostics::{ProtocolSupport, config_timestamp, session_info};

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/overview.ui")]
    pub struct OverviewPage {
        #[template_child]
        pub power_switch: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub row_session: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub session_status: TemplateChild<gtk::Label>,
        #[template_child]
        pub row_compositor: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub compositor_status: TemplateChild<gtk::Label>,
        #[template_child]
        pub row_protocol: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub protocol_status: TemplateChild<gtk::Label>,
        #[template_child]
        pub protocol_spinner: TemplateChild<gtk::Spinner>,
        #[template_child]
        pub row_daemon: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub daemon_status: TemplateChild<gtk::Label>,
        #[template_child]
        pub monitors_row: TemplateChild<adw::ExpanderRow>,
        #[template_child]
        pub row_config_path: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub copy_path_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub row_config_time: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub row_issues: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub health_status: TemplateChild<gtk::Label>,
        #[template_child]
        pub issues_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub row_reserved: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub row_open_config: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub row_open_folder: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub row_preview: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub row_copy_command: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub row_reload: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub row_defaults: TemplateChild<adw::ActionRow>,
        pub controller: RefCell<Option<SettingsController>>,
        pub monitor_rows: RefCell<Vec<adw::ActionRow>>,
        pub power_busy: Cell<bool>,
        pub power_updating: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for OverviewPage {
        const NAME: &'static str = "MiuniOverviewPage";
        type Type = super::OverviewPage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl adw::subclass::prelude::PreferencesPageImpl for OverviewPage {}

    impl ObjectImpl for OverviewPage {}
    impl WidgetImpl for OverviewPage {}
}

glib::wrapper! {
    pub struct OverviewPage(ObjectSubclass<imp::OverviewPage>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl OverviewPage {
    pub fn new(context: &Rc<AppContext>) -> Self {
        let page: Self = glib::Object::builder().build();
        page.setup(context);
        page
    }

    fn controller(&self) -> SettingsController {
        self.imp()
            .controller
            .borrow()
            .clone()
            .expect("overview controller")
    }

    fn setup(&self, context: &Rc<AppContext>) {
        self.imp()
            .controller
            .replace(Some(context.controller.clone()));
        let controller = context.controller.clone();

        self.populate_session();
        self.populate_monitors();
        self.refresh();

        if std::env::var_os("FLATPAK_ID").is_some() {
            self.imp().power_switch.set_sensitive(false);
            self.imp()
                .power_switch
                .set_subtitle(&gettext("Flatpak 沙箱内无法管理宿主机输入法"));
        } else {
            self.imp().power_switch.connect_active_notify(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |row| {
                    let imp = page.imp();
                    if imp.power_updating.get() || imp.power_busy.get() {
                        return;
                    }
                    page.set_daemon_power(row.is_active());
                }
            ));
        }

        let weak = self.downgrade();
        controller.run_background(
            |_cancellable| {
                (
                    platform::wayland::probe_protocols(),
                    platform::process::daemon_pid(),
                )
            },
            move |(support, pid)| {
                if let Some(page) = weak.upgrade() {
                    page.apply_probe(support, pid);
                }
            },
        );

        let weak = self.downgrade();
        glib::timeout_add_seconds_local(2, move || {
            let Some(page) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let imp = page.imp();
            if !imp.power_busy.get() && imp.power_switch.is_sensitive() {
                let pid = platform::process::daemon_pid();
                page.apply_daemon_pid(pid);
            }
            glib::ControlFlow::Continue
        });

        self.imp().copy_path_button.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.copy_path()
        ));

        self.imp().row_open_config.connect_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.open_config()
        ));
        self.imp().row_open_folder.connect_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.open_folder()
        ));
        self.imp().row_preview.connect_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.preview()
        ));
        self.imp().row_copy_command.connect_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.copy_command()
        ));
        self.imp().row_reload.connect_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                let _ = page.activate_action("app.reload", None);
            }
        ));
        self.imp().row_defaults.connect_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                let _ = page.activate_action("app.reset", None);
            }
        ));

        for signal in [true, false] {
            if signal {
                self.imp().row_issues.connect_activated(glib::clone!(
                    #[weak(rename_to = page)]
                    self,
                    move |_| page.show_issues()
                ));
            } else {
                self.imp().issues_button.connect_clicked(glib::clone!(
                    #[weak(rename_to = page)]
                    self,
                    move |_| page.show_issues()
                ));
            }
        }
    }

    fn populate_session(&self) {
        let info = session_info();
        let imp = self.imp();
        if info.wayland {
            set_status(&imp.session_status, &gettext("Wayland"), "status-ok");
        } else {
            set_status(&imp.session_status, &gettext("非 Wayland"), "status-error");
        }
        let display = if info.wayland_display.is_empty() {
            gettext("未知显示名")
        } else {
            info.wayland_display.clone()
        };
        imp.row_session
            .set_subtitle(&format!("{} · {display}", info.session_type));

        if info.niri {
            set_status(&imp.compositor_status, &gettext("niri"), "status-ok");
            imp.row_compositor
                .set_subtitle(&gettext("检测到 NIRI_SOCKET；平铺布局交给 niri"));
        } else {
            set_status(
                &imp.compositor_status,
                &gettext("其他合成器"),
                "status-warning",
            );
            imp.row_compositor
                .set_subtitle(&gettext("未检测到 niri IPC；界面仍保持 Wayland only"));
        }
    }

    fn populate_monitors(&self) {
        let imp = self.imp();
        for row in imp.monitor_rows.borrow_mut().drain(..) {
            imp.monitors_row.remove(&row);
        }
        let Some(display) = gdk::Display::default() else {
            imp.monitors_row.set_subtitle(&gettext("没有可用显示"));
            return;
        };
        let monitors = display.monitors();
        let mut rows = imp.monitor_rows.borrow_mut();
        for index in 0..monitors.n_items() {
            let Some(monitor) = monitors.item(index).and_downcast::<gdk::Monitor>() else {
                continue;
            };
            let connector = monitor.connector().map(|value| value.to_string());
            let model = monitor
                .model()
                .map(|value| value.to_string())
                .unwrap_or_default();
            let title = connector
                .filter(|value| !value.is_empty())
                .or_else(|| Some(model).filter(|value| !value.is_empty()))
                .unwrap_or_else(|| format!("{} {}", gettext("输出"), index + 1));
            let geometry = monitor.geometry();
            let scale = monitor.scale_factor();
            let subtitle = format!(
                "{}×{} · {} {}%",
                geometry.width(),
                geometry.height(),
                gettext("缩放"),
                scale * 100
            );
            let row = adw::ActionRow::builder()
                .title(&title)
                .subtitle(&subtitle)
                .build();
            let icon = gtk::Image::from_icon_name("video-display-symbolic");
            icon.add_css_class("dim-label");
            row.add_prefix(&icon);
            imp.monitors_row.add_row(&row);
            rows.push(row);
        }
        imp.monitors_row
            .set_subtitle(&format!("{} {}", monitors.n_items(), gettext("个输出")));
    }

    fn apply_probe(&self, support: ProtocolSupport, pid: Option<u32>) {
        let imp = self.imp();
        imp.protocol_spinner.set_spinning(false);
        imp.protocol_spinner.set_visible(false);
        if let Some(error) = &support.error {
            set_status(&imp.protocol_status, &gettext("探测失败"), "status-error");
            imp.row_protocol.set_subtitle(error);
        } else if support.input_method_v2 {
            set_status(&imp.protocol_status, &gettext("可用"), "status-ok");
            imp.row_protocol.set_subtitle(&format!(
                "input-method-v2 · text-input-v3: {} · layer-shell: {}",
                yes_no(support.text_input_v3),
                yes_no(support.layer_shell)
            ));
        } else {
            set_status(&imp.protocol_status, &gettext("缺失"), "status-error");
            imp.row_protocol
                .set_subtitle(&gettext("合成器未暴露 zwp_input_method_manager_v2"));
        }
        self.apply_daemon_pid(pid);
    }

    fn apply_daemon_pid(&self, pid: Option<u32>) {
        let imp = self.imp();
        match pid {
            Some(pid) => {
                set_status(
                    &imp.daemon_status,
                    &format!("{} {pid}", gettext("运行中")),
                    "status-ok",
                );
                imp.power_updating.set(true);
                imp.power_switch.set_active(true);
                imp.power_updating.set(false);
                if !imp.power_busy.get() {
                    imp.power_switch
                        .set_subtitle(&format!("{} · PID {pid}", gettext("运行中")));
                }
            }
            None => {
                set_status(&imp.daemon_status, &gettext("未运行"), "status-warning");
                imp.power_updating.set(true);
                imp.power_switch.set_active(false);
                imp.power_updating.set(false);
                if !imp.power_busy.get() {
                    imp.power_switch.set_subtitle(&gettext("已停止"));
                }
            }
        }
    }

    fn set_daemon_power(&self, enabled: bool) {
        let imp = self.imp();
        if imp.power_busy.replace(true) {
            return;
        }
        imp.power_switch.set_sensitive(false);
        imp.power_switch.set_subtitle(&gettext(if enabled {
            "正在启动…"
        } else {
            "正在停止…"
        }));
        let weak = self.downgrade();
        self.controller().run_background(
            move |_cancellable| platform::process::set_daemon_enabled(enabled),
            move |result| {
                let Some(page) = weak.upgrade() else {
                    return;
                };
                let imp = page.imp();
                imp.power_busy.set(false);
                let flatpak = std::env::var_os("FLATPAK_ID").is_some();
                imp.power_switch.set_sensitive(!flatpak);
                match result {
                    Ok(pid) => page.apply_daemon_pid(pid),
                    Err(error) => {
                        page.controller()
                            .toast(format!("{}: {error}", gettext("切换输入法失败")), false);
                        page.apply_daemon_pid(platform::process::daemon_pid());
                    }
                }
            },
        );
    }

    fn issues_text(&self) -> (usize, Vec<String>) {
        let controller = self.controller();
        let mut lines: Vec<String> = controller
            .validate()
            .into_iter()
            .map(|issue| format!("{}: {}", issue.path, issue.message))
            .collect();
        let parse_issues = controller.load_issue_count();
        if parse_issues > 0 {
            lines.push(format!("{}：{parse_issues}", gettext("配置文件解析问题")));
        }
        let count = lines.len();
        (count, lines)
    }

    fn show_issues(&self) {
        let (_, lines) = self.issues_text();
        let body = if lines.is_empty() {
            gettext("没有发现问题。")
        } else {
            lines.join("\n")
        };
        let dialog = adw::AlertDialog::builder()
            .heading(gettext("配置问题"))
            .body(body)
            .build();
        dialog.add_response("close", &gettext("关闭"));
        dialog.set_default_response(Some("close"));
        dialog.present(Some(self));
    }

    fn copy_path(&self) {
        let path = self.controller().path();
        self.clipboard().set_text(&path);
        self.controller().toast(gettext("已复制配置路径"), false);
    }

    fn copy_command(&self) {
        let command = platform::process::daemon_command();
        self.clipboard().set_text(command);
        self.controller().toast(gettext("已复制启动命令"), false);
    }

    fn open_config(&self) {
        let path = std::path::PathBuf::from(self.controller().path());
        let result = if path.exists() {
            platform::files::open_file(&path)
        } else {
            platform::files::open_folder(path.parent().unwrap_or(std::path::Path::new(".")))
        };
        if let Err(error) = result {
            self.controller().toast(error, false);
        }
    }

    fn open_folder(&self) {
        let path = std::path::PathBuf::from(self.controller().path());
        let folder = path.parent().unwrap_or(std::path::Path::new("."));
        if let Err(error) = platform::files::open_folder(folder) {
            self.controller().toast(error, false);
        }
    }

    fn preview(&self) {
        ConfigPreview::new(&self.controller().to_toml()).present_for(self);
    }
}

impl SettingsPage for OverviewPage {
    fn refresh(&self) {
        let controller = self.controller();
        let imp = self.imp();
        let path = controller.path();
        imp.row_config_path.set_subtitle(&path);
        imp.row_config_time.set_subtitle(
            &config_timestamp(std::path::Path::new(&path))
                .unwrap_or_else(|| gettext("文件尚未创建")),
        );

        let (count, lines) = self.issues_text();
        imp.issues_button.set_visible(count > 0);
        if count == 0 {
            set_status(&imp.health_status, &gettext("正常"), "status-ok");
            imp.row_issues
                .set_subtitle(&gettext("配置值和触发键均有效"));
        } else {
            set_status(
                &imp.health_status,
                &format!("{count} {}", gettext("个问题")),
                "status-error",
            );
            imp.row_issues
                .set_subtitle(lines.first().map(String::as_str).unwrap_or(""));
        }

        let reserved: Vec<&str> = miuni_config::option_specs()
            .iter()
            .filter(|spec| spec.status == Status::Reserved)
            .map(|spec| spec.path)
            .collect();
        imp.row_reserved.set_subtitle(&if reserved.is_empty() {
            gettext("没有预留选项")
        } else {
            format!("{}: {}", gettext("预留"), reserved.join(", "))
        });
    }
}

fn set_status(label: &gtk::Label, text: &str, class: &str) {
    label.set_text(text);
    for candidate in ["status-ok", "status-warning", "status-error", "dim-label"] {
        label.remove_css_class(candidate);
    }
    label.add_css_class(class);
}

fn yes_no(value: bool) -> String {
    if value {
        gettext("是")
    } else {
        gettext("否")
    }
}
