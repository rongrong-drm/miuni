//! Personal dictionaries: settings, installed list and detail navigation.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gio, glib};

use crate::ui::controller::{AppContext, SettingsController};
use crate::ui::dict_row::DictRow;
use crate::ui::dictionary_detail::DictionaryDetail;
use crate::ui::page::SettingsPage;
use crate::ui::row;
use miuni_settings_core::dictionaries::{self, DictInfo};

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/dictionaries.ui")]
    pub struct DictionariesPage {
        #[template_child]
        pub enabled_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub dir_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub clear_dir_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub default_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub refresh_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub open_root_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub dict_list: TemplateChild<gtk::ListView>,
        #[template_child]
        pub empty_page: TemplateChild<adw::StatusPage>,
        pub controller: RefCell<Option<SettingsController>>,
        pub context: RefCell<Option<Rc<AppContext>>>,
        pub store: RefCell<Option<gio::ListStore>>,
        pub dictionaries: RefCell<Vec<DictInfo>>,
        pub opened_debug_dictionary: std::cell::Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DictionariesPage {
        const NAME: &'static str = "MiuniDictionariesPage";
        type Type = super::DictionariesPage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl adw::subclass::prelude::PreferencesPageImpl for DictionariesPage {}

    impl ObjectImpl for DictionariesPage {}
    impl WidgetImpl for DictionariesPage {}
}

glib::wrapper! {
    pub struct DictionariesPage(ObjectSubclass<imp::DictionariesPage>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl DictionariesPage {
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
            .expect("dictionaries controller")
    }

    fn setup(&self, context: &Rc<AppContext>) {
        let controller = context.controller.clone();
        self.imp().controller.replace(Some(controller.clone()));
        self.imp().context.replace(Some(context.clone()));
        let imp = self.imp();

        row::bind_switch(&imp.enabled_row, &controller, "user_dict.enabled");
        labels_row(&imp.dir_row, "user_dict.dir");
        row::bind_entry(&imp.default_row, &controller, "user_dict.default");

        imp.dir_row.connect_activated(glib::clone!(
            #[strong]
            context,
            #[weak(rename_to = page)]
            self,
            move |_| {
                row::choose_folder(
                    &context,
                    &page,
                    "user_dict.dir",
                    &gettext("选择个人词库根目录"),
                );
            }
        ));
        imp.clear_dir_button.connect_clicked(glib::clone!(
            #[weak]
            controller,
            move |_| {
                controller.set_text("user_dict.dir", "");
                controller.toast(gettext("已恢复默认词库目录"), false);
            }
        ));

        imp.refresh_button.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.scan()
        ));
        imp.open_root_button.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.open_root()
        ));
        imp.refresh_button
            .update_property(&[gtk::accessible::Property::Label(&gettext("重新扫描词库"))]);
        imp.open_root_button
            .update_property(&[gtk::accessible::Property::Label(&gettext("打开词库目录"))]);

        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::new(Some(store.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        imp.dict_list.set_model(Some(&selection));
        imp.dict_list.set_factory(Some(&dict_factory()));
        imp.store.replace(Some(store));

        imp.dict_list.connect_activate(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |list, position| {
                let Some(item) = list.model().and_then(|model| model.item(position)) else {
                    return;
                };
                let Some(object) = item.downcast_ref::<glib::BoxedAnyObject>() else {
                    return;
                };
                let info = object.borrow::<DictInfo>().clone();
                page.open_detail(&info);
            }
        ));

        let weak = self.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(page) = weak.upgrade() {
                page.scan();
            }
        });

        self.refresh();
    }

    fn scan(&self) {
        let controller = self.controller();
        let root = dictionaries::root(&controller.get_text("user_dict.dir"));
        let root_for_display = root.clone();
        let weak = self.downgrade();
        controller.run_background(
            move |_cancellable| dictionaries::scan(&root),
            move |result| {
                if let Some(page) = weak.upgrade() {
                    page.apply_scan(root_for_display, result);
                }
            },
        );
    }

    fn apply_scan(&self, root: std::path::PathBuf, result: Result<Vec<DictInfo>, String>) {
        let imp = self.imp();
        match result {
            Ok(dictionaries) => {
                if let Some(store) = imp.store.borrow().as_ref() {
                    store.remove_all();
                    for info in &dictionaries {
                        store.append(&glib::BoxedAnyObject::new(info.clone()));
                    }
                }
                imp.empty_page.set_visible(dictionaries.is_empty());
                imp.dict_list.set_visible(!dictionaries.is_empty());
                imp.dict_list
                    .set_tooltip_text(Some(&root.display().to_string()));
                if !imp.opened_debug_dictionary.get() {
                    if let Some(name) = std::env::var_os("MIUNI_SETTINGS_OPEN_DICT") {
                        let name = name.to_string_lossy();
                        if let Some(info) = dictionaries
                            .iter()
                            .find(|info| info.name == name.as_ref())
                            .cloned()
                        {
                            imp.opened_debug_dictionary.set(true);
                            *imp.dictionaries.borrow_mut() = dictionaries.clone();
                            self.open_detail(&info);
                            return;
                        }
                    }
                }
                *imp.dictionaries.borrow_mut() = dictionaries;
            }
            Err(error) => {
                self.controller().toast(error, false);
                imp.empty_page.set_visible(true);
                imp.dict_list.set_visible(false);
            }
        }
        self.refresh();
    }

    fn open_root(&self) {
        let root = dictionaries::root(&self.controller().get_text("user_dict.dir"));
        if let Err(error) = crate::platform::files::open_folder(&root) {
            self.controller().toast(error, false);
        }
    }

    fn open_detail(&self, info: &DictInfo) {
        let Some(context) = self.imp().context.borrow().clone() else {
            return;
        };
        let detail = DictionaryDetail::new(&context, info);
        let title = format!("{}：{}", gettext("词库"), info.name);
        let navigation_page = adw::NavigationPage::builder()
            .title(&title)
            .child(&detail)
            .build();
        let Some(navigation) = self
            .ancestor(adw::NavigationView::static_type())
            .and_downcast::<adw::NavigationView>()
        else {
            return;
        };
        navigation.push(&navigation_page);
        if let Some(split_view) = self
            .ancestor(adw::OverlaySplitView::static_type())
            .and_downcast::<adw::OverlaySplitView>()
        {
            if split_view.is_collapsed() {
                split_view.set_show_sidebar(false);
            }
        }
    }
}

fn labels_row(widget: &adw::ActionRow, path: &str) {
    crate::ui::labels::apply_row(widget, path);
}

fn dict_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        item.set_child(Some(&DictRow::new()));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(row) = item.child().and_downcast::<DictRow>() else {
            return;
        };
        let Some(object) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
            return;
        };
        let info = object.borrow::<DictInfo>();
        row.bind(&info);
    });
    factory
}

impl SettingsPage for DictionariesPage {
    fn refresh(&self) {
        let controller = self.controller();
        let imp = self.imp();
        row::refresh_switch(&imp.enabled_row, &controller, "user_dict.enabled");
        row::refresh_entry(&imp.default_row, &controller, "user_dict.default");
        let configured = controller.get_text("user_dict.dir");
        let root = dictionaries::root(&configured);
        if configured.trim().is_empty() {
            imp.dir_row
                .set_subtitle(&format!("{} · {}", gettext("默认目录"), root.display()));
        } else {
            imp.dir_row.set_subtitle(&root.display().to_string());
        }
        imp.clear_dir_button
            .set_sensitive(!configured.trim().is_empty());
    }
}
