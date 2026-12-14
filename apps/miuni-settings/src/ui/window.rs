//! Main application window: responsive sidebar, navigation and actions.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{ListBox, gio, glib};

use crate::ui::controller::{AppContext, SettingsController};
use crate::ui::page::{PageHandle, SettingsPage};
use crate::ui::pages::advanced::AdvancedPage;
use crate::ui::pages::candidates::CandidatesPage;
use crate::ui::pages::chinese::ChinesePage;
use crate::ui::pages::dictionaries::DictionariesPage;
use crate::ui::pages::japanese::JapanesePage;
use crate::ui::pages::languages::LanguagesPage;
use crate::ui::pages::modes::ModesPage;
use crate::ui::pages::overview::OverviewPage;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/window.ui")]
    pub struct MiuniWindow {
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub header_bar: TemplateChild<adw::HeaderBar>,
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub sidebar_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub back_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub dirty_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub save_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub split_view: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub sidebar_list: TemplateChild<ListBox>,
        #[template_child]
        pub navigation: TemplateChild<adw::NavigationView>,
        #[template_child]
        pub page_stack: TemplateChild<gtk::Stack>,
        pub context: RefCell<Option<Rc<AppContext>>>,
        pub pages: RefCell<Vec<PageHandle>>,
        pub page_rows: RefCell<Vec<gtk::ListBoxRow>>,
        pub closing: Cell<bool>,
        pub pending_close: Cell<bool>,
        pub selecting: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MiuniWindow {
        const NAME: &'static str = "MiuniWindow";
        type Type = super::MiuniWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl ObjectImpl for MiuniWindow {}
    impl WidgetImpl for MiuniWindow {}
    impl WindowImpl for MiuniWindow {}
    impl ApplicationWindowImpl for MiuniWindow {}
    impl adw::subclass::prelude::AdwApplicationWindowImpl for MiuniWindow {}
}

glib::wrapper! {
    pub struct MiuniWindow(ObjectSubclass<imp::MiuniWindow>)
        @extends adw::ApplicationWindow, gtk::ApplicationWindow, gtk::Window, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native,
        gtk::Root, gtk::ShortcutManager, gio::ActionGroup, gio::ActionMap;
}

impl MiuniWindow {
    pub fn new(application: &adw::Application, controller: SettingsController) -> Self {
        let window: Self = glib::Object::builder()
            .property("application", application)
            .build();
        window.setup(controller);
        window
    }

    fn controller(&self) -> SettingsController {
        self.imp()
            .context
            .borrow()
            .as_ref()
            .map(|context| context.controller.clone())
            .expect("window context")
    }

    fn setup(&self, controller: SettingsController) {
        self.set_icon_name(Some("io.github.miuni.Settings"));
        let context = AppContext::new(controller);
        self.imp().context.replace(Some(context.clone()));

        let imp = self.imp();
        imp.sidebar_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.toggle_sidebar()
        ));
        imp.back_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.go_back()
        ));
        imp.save_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.save();
            }
        ));
        imp.menu_button
            .update_property(&[gtk::accessible::Property::Label(&gettext("主菜单"))]);
        imp.search_entry
            .update_property(&[gtk::accessible::Property::Label(&gettext("搜索设置页面"))]);
        imp.back_button
            .update_property(&[gtk::accessible::Property::Label(&gettext("返回"))]);
        imp.sidebar_button
            .update_property(&[gtk::accessible::Property::Label(&gettext("显示侧栏"))]);

        self.build_pages(&context);

        imp.sidebar_list.connect_row_selected(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, row| {
                if window.imp().selecting.get() {
                    return;
                }
                if let Some(row) = row {
                    window.select_page(row.index() as usize);
                }
            }
        ));
        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |entry| window.filter_pages(&entry.text().to_lowercase())
        ));

        imp.navigation.connect_notify_local(
            Some("visible-page"),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, _| window.sync_header()
            ),
        );
        imp.navigation.connect_notify_local(
            Some("can-pop"),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, _| window.sync_header()
            ),
        );

        context.controller.connect_dirty_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |controller| window.sync_dirty(controller.dirty())
        ));
        context.controller.connect_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _| window.refresh_pages()
        ));
        context.controller.connect_bulk_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.refresh_pages()
        ));
        context.controller.connect_toast(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, message, undo| window.show_toast(message, undo)
        ));
        context.controller.connect_saved(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |controller, success| {
                window.sync_dirty(controller.dirty());
                if !window.imp().pending_close.replace(false) {
                    return;
                }
                if success {
                    window.close_now();
                }
            }
        ));

        self.connect_destroy(glib::clone!(
            #[strong]
            context,
            move |_| context.controller.cancel_all()
        ));

        let weak_window = self.downgrade();
        self.connect_close_request(move |_| {
            if let Some(window) = weak_window.upgrade() {
                window.request_close()
            } else {
                glib::Propagation::Proceed
            }
        });

        self.sync_dirty(context.controller.dirty());
        self.select_page(0);
        if let Ok(id) = std::env::var("MIUNI_SETTINGS_PAGE") {
            self.select_page_by_id(&id);
        }
    }

    fn build_pages(&self, context: &Rc<AppContext>) {
        let overview = OverviewPage::new(context);
        let languages = LanguagesPage::new(context);
        let chinese = ChinesePage::new(context);
        let japanese = JapanesePage::new(context);
        let modes = ModesPage::new(context);
        let candidates = CandidatesPage::new(context);
        let dictionaries = DictionariesPage::new(context);
        let advanced = AdvancedPage::new(context);

        let pages = vec![
            PageHandle::new(
                "overview",
                &gettext("概览"),
                &gettext("会话、输入法协议与配置健康"),
                "go-home-symbolic",
                &overview,
            ),
            PageHandle::new(
                "languages",
                &gettext("语言"),
                &gettext("槽位、拼装与切换按键"),
                "preferences-desktop-locale-symbolic",
                &languages,
            ),
            PageHandle::new(
                "chinese",
                &gettext("中文"),
                &gettext("拼音、五笔与词库"),
                "accessories-character-map-symbolic",
                &chinese,
            ),
            PageHandle::new(
                "japanese",
                &gettext("日文"),
                &gettext("罗马字、旧字体与词典"),
                "input-keyboard-symbolic",
                &japanese,
            ),
            PageHandle::new(
                "modes",
                &gettext("输入模式"),
                &gettext("U 与 V 临时模式"),
                "keyboard-brightness-symbolic",
                &modes,
            ),
            PageHandle::new(
                "candidates",
                &gettext("候选与配色"),
                &gettext("字体、尺寸和颜色"),
                "preferences-desktop-theme-symbolic",
                &candidates,
            ),
            PageHandle::new(
                "dictionaries",
                &gettext("个人词库"),
                &gettext("浏览与检查词条"),
                "accessories-dictionary-symbolic",
                &dictionaries,
            ),
            PageHandle::new(
                "advanced",
                &gettext("高级"),
                &gettext("解码权重与调试"),
                "applications-engineering-symbolic",
                &advanced,
            ),
        ];

        let imp = self.imp();
        for (index, page) in pages.iter().enumerate() {
            imp.page_stack.add_named(&page.widget, Some(page.id));
            let row = page.action_row();
            imp.sidebar_list.append(&row);
            if let Some(list_row) = imp.sidebar_list.row_at_index(index as i32) {
                imp.page_rows.borrow_mut().push(list_row);
            }
        }
        imp.pages.replace(pages);
        if let Some(row) = imp.sidebar_list.row_at_index(0) {
            imp.sidebar_list.select_row(Some(&row));
        }
    }

    fn select_page_by_id(&self, id: &str) {
        let index = self
            .imp()
            .pages
            .borrow()
            .iter()
            .position(|page| page.id == id)
            .unwrap_or(0);
        self.select_page(index);
    }

    fn select_page(&self, index: usize) {
        if self.imp().selecting.get() {
            return;
        }
        self.imp().selecting.set(true);
        let imp = self.imp();
        let pages = imp.pages.borrow();
        let Some(page) = pages.get(index) else {
            self.imp().selecting.set(false);
            return;
        };
        let id = page.id;
        let title = page.title.clone();
        let subtitle = page.subtitle.clone();
        drop(pages);

        while navigation_can_pop(&imp.navigation) {
            imp.navigation.pop();
        }
        imp.page_stack.set_visible_child_name(id);
        imp.title_label.set_text(&title);
        imp.subtitle_label.set_text(&subtitle);
        self.set_title(Some(&format!("{} — {title}", gettext("Miuni 设置"))));
        imp.sidebar_list
            .select_row(imp.sidebar_list.row_at_index(index as i32).as_ref());
        if imp.split_view.is_collapsed() {
            imp.split_view.set_show_sidebar(false);
        }
        imp.back_button.set_visible(false);
        imp.selecting.set(false);
    }

    fn sync_header(&self) {
        let imp = self.imp();
        let can_pop = navigation_can_pop(&imp.navigation);
        imp.back_button.set_visible(can_pop);
        if can_pop {
            if let Some(page) = imp.navigation.visible_page() {
                imp.title_label.set_text(&page.title());
                imp.subtitle_label.set_text("");
                self.set_title(Some(&format!(
                    "{} — {}",
                    gettext("Miuni 设置"),
                    page.title()
                )));
            }
        } else if let Some(index) = imp
            .sidebar_list
            .selected_row()
            .map(|row| row.index() as usize)
        {
            if let Some(page) = imp.pages.borrow().get(index) {
                imp.title_label.set_text(&page.title);
                imp.subtitle_label.set_text(&page.subtitle);
                self.set_title(Some(&format!("{} — {}", gettext("Miuni 设置"), page.title)));
            }
        }
    }

    fn sync_dirty(&self, dirty: bool) {
        let imp = self.imp();
        imp.dirty_label.set_visible(dirty);
        imp.dirty_label.set_text(&gettext("未保存"));
        if dirty {
            imp.dirty_label.add_css_class("accent");
        }
        imp.save_button.set_sensitive(dirty);
        if let Some(action) = self
            .application()
            .and_then(|application| application.lookup_action("save"))
            .and_then(|action| action.downcast::<gio::SimpleAction>().ok())
        {
            action.set_enabled(dirty);
        }
    }

    fn filter_pages(&self, query: &str) {
        let imp = self.imp();
        let pages = imp.pages.borrow();
        let rows = imp.page_rows.borrow();
        for (row, page) in rows.iter().zip(pages.iter()) {
            row.set_visible(query.is_empty() || page.title.to_lowercase().contains(query));
        }
    }

    fn refresh_pages(&self) {
        let pages = self.imp().pages.borrow();
        for page in pages.iter() {
            page.refresh();
        }
    }

    /// Validate and start writing the configuration. Returns whether a write
    /// was started; validation errors are shown in a dialog instead.
    pub fn save(&self) -> bool {
        let controller = self.controller();
        let issues = controller.validate();
        if issues.is_empty() {
            let started = controller.save_async();
            if started {
                // Turn grey while the worker writes; `saved` restores it on
                // failure.
                self.imp().save_button.set_sensitive(false);
            }
            started
        } else {
            let body = issues
                .iter()
                .take(12)
                .map(|issue| format!("{}: {}", issue.path, issue.message))
                .collect::<Vec<_>>()
                .join("\n");
            let dialog = adw::AlertDialog::builder()
                .heading(gettext("配置有误，未保存"))
                .body(body)
                .build();
            dialog.add_response("close", &gettext("关闭"));
            dialog.set_default_response(Some("close"));
            dialog.set_close_response("close");
            dialog.present(Some(self));
            false
        }
    }

    pub fn reload(&self) {
        let controller = self.controller();
        if !controller.dirty() {
            controller.reload();
            self.refresh_pages();
            return;
        }
        let dialog = adw::AlertDialog::builder()
            .heading(gettext("丢弃未保存的修改？"))
            .body(gettext("将从磁盘重新读取配置。"))
            .build();
        dialog.add_response("cancel", &gettext("取消"));
        dialog.add_response("reload", &gettext("重新载入"));
        dialog.set_response_appearance("reload", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, response| {
                    if response == "reload" {
                        window.controller().reload();
                        window.refresh_pages();
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }

    pub fn reset(&self) {
        let dialog = adw::AlertDialog::builder()
            .heading(gettext("恢复全部默认值？"))
            .body(gettext(
                "当前修改会被替换；可以用 Ctrl+Z 撤销。保存后才会写入磁盘。",
            ))
            .build();
        dialog.add_response("cancel", &gettext("取消"));
        dialog.add_response("reset", &gettext("恢复默认值"));
        dialog.set_response_appearance("reset", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, response| {
                    if response == "reset" {
                        window.controller().reset_to_defaults();
                        window.refresh_pages();
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }

    pub fn preview_config(&self) {
        crate::ui::config_preview::ConfigPreview::new(&self.controller().to_toml())
            .present_for(self);
    }

    pub fn undo(&self) {
        if self.controller().undo() {
            self.refresh_pages();
        }
    }

    pub fn toggle_sidebar(&self) {
        let imp = self.imp();
        imp.split_view
            .set_show_sidebar(!imp.split_view.shows_sidebar());
    }

    pub fn focus_search(&self) {
        if self.imp().split_view.is_collapsed() {
            self.imp().split_view.set_show_sidebar(true);
        }
        self.imp().search_entry.grab_focus();
    }

    pub fn go_back(&self) {
        let imp = self.imp();
        if navigation_can_pop(&imp.navigation) {
            imp.navigation.pop();
        } else if imp.split_view.is_collapsed() {
            imp.split_view.set_show_sidebar(false);
        }
    }

    /// Scroll the visible page for three seconds and print frame statistics.
    /// Enabled with `MIUNI_TRACE_FRAMES=1`; used for the performance report.
    pub fn start_frame_probe(&self) {
        let Some(page) = self.imp().page_stack.visible_child() else {
            return;
        };
        let Some(scrolled) = find_scrolled_window(&page) else {
            eprintln!("miuni-settings: frame probe found no scrolled window");
            return;
        };
        eprintln!("miuni-settings: frame probe started");
        let adjustment = scrolled.vadjustment();
        adjustment.set_value(0.0);
        let samples = Rc::new(RefCell::new(Vec::<i64>::new()));
        scrolled.add_tick_callback(move |_widget, clock| {
            let mut samples = samples.borrow_mut();
            samples.push(clock.frame_time());
            let maximum = (adjustment.upper() - adjustment.page_size()).max(0.0);
            adjustment.set_value((adjustment.value() + 22.0).min(maximum));
            if samples.len() < 180 {
                return glib::ControlFlow::Continue;
            }
            let deltas: Vec<f64> = samples
                .windows(2)
                .map(|pair| (pair[1] - pair[0]) as f64 / 1000.0)
                .collect();
            let average = deltas.iter().sum::<f64>() / deltas.len().max(1) as f64;
            let mut sorted = deltas.clone();
            sorted.sort_by(|left, right| left.total_cmp(right));
            let p95 = sorted
                .get((sorted.len() as f64 * 0.95) as usize)
                .copied()
                .unwrap_or(0.0);
            let worst = sorted.last().copied().unwrap_or(0.0);
            eprintln!(
                "miuni-settings: scroll frames {} avg {:.2} ms p95 {:.2} ms worst {:.2} ms",
                deltas.len(),
                average,
                p95,
                worst
            );
            glib::ControlFlow::Break
        });
    }

    pub fn show_toast(&self, message: &str, undo: bool) {
        let toast = adw::Toast::new(message);
        toast.set_timeout(4);
        if undo {
            toast.set_button_label(Some(&gettext("撤销")));
            toast.set_action_name(Some("app.undo"));
        }
        self.imp().toast_overlay.add_toast(toast);
    }

    fn request_close(&self) -> glib::Propagation {
        if self.imp().closing.get() {
            return glib::Propagation::Proceed;
        }
        let controller = self.controller();
        if !controller.dirty() {
            controller.cancel_all();
            return glib::Propagation::Proceed;
        }
        if controller.saving() {
            // A save is already in flight (the user just pressed Save): let it
            // finish and close without asking again.
            self.imp().pending_close.set(true);
            return glib::Propagation::Stop;
        }
        let dialog = adw::AlertDialog::builder()
            .heading(gettext("是否保存修改？"))
            .body(gettext("关闭前保存本次修改，或不保存直接退出。"))
            .build();
        dialog.add_response("cancel", &gettext("取消"));
        dialog.add_response("discard", &gettext("不保存"));
        dialog.add_response("save", &gettext("保存并退出"));
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, response| match response {
                    "save" => window.save_then_close(),
                    "discard" => window.close_now(),
                    _ => {}
                }
            ),
        );
        dialog.present(Some(self));
        glib::Propagation::Stop
    }

    fn save_then_close(&self) {
        self.imp().pending_close.set(true);
        if !self.save() {
            self.imp().pending_close.set(false);
        }
    }

    fn close_now(&self) {
        if self.imp().closing.replace(true) {
            return;
        }
        self.controller().cancel_all();
        self.destroy();
    }
}

fn find_scrolled_window(widget: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
    if let Some(scrolled) = widget.downcast_ref::<gtk::ScrolledWindow>() {
        return Some(scrolled.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = find_scrolled_window(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

fn navigation_can_pop(navigation: &adw::NavigationView) -> bool {
    navigation.navigation_stack().n_items() > 1
}

impl SettingsPage for MiuniWindow {
    fn refresh(&self) {
        self.refresh_pages();
    }
}
