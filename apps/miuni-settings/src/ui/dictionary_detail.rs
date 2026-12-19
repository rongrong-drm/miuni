//! Detail page for one personal dictionary, with a virtualized, filtered list.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use glib::variant::ToVariant;
use gtk::{gio, glib};

use crate::ui::controller::AppContext;
use miuni_settings_core::dictionaries::{self, DictInfo, Entry};

const CHUNK: usize = 250;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/dict-detail.ui")]
    pub struct DictionaryDetail {
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub entry_scrolled: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub entry_list: TemplateChild<gtk::ListView>,
        #[template_child]
        pub loading_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub footer_label: TemplateChild<gtk::Label>,
        pub total: Cell<usize>,
        pub store: RefCell<Option<gio::ListStore>>,
        pub filter_model: RefCell<Option<gtk::FilterListModel>>,
        pub query: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DictionaryDetail {
        const NAME: &'static str = "MiuniDictionaryDetail";
        type Type = super::DictionaryDetail;
        type ParentType = gtk::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl gtk::subclass::prelude::BoxImpl for DictionaryDetail {}

    impl ObjectImpl for DictionaryDetail {}
    impl WidgetImpl for DictionaryDetail {}
}

glib::wrapper! {
    pub struct DictionaryDetail(ObjectSubclass<imp::DictionaryDetail>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl DictionaryDetail {
    pub fn new(context: &Rc<AppContext>, info: &DictInfo) -> Self {
        let detail: Self = glib::Object::builder().build();
        detail.setup(context, info);
        detail
    }

    fn setup(&self, context: &Rc<AppContext>, info: &DictInfo) {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let query = self.imp().query.clone();
        let query_for_filter = query.clone();
        let filter = gtk::CustomFilter::new(move |object| {
            let Some(object) = object.downcast_ref::<glib::BoxedAnyObject>() else {
                return true;
            };
            let query = query_for_filter.borrow();
            if query.is_empty() {
                return true;
            }
            let entry = object.borrow::<Entry>();
            entry.surface.to_lowercase().contains(&*query)
                || entry.code.to_lowercase().contains(&*query)
        });
        let filter_model = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
        let selection = gtk::NoSelection::new(Some(filter_model.clone()));
        self.imp().entry_list.set_model(Some(&selection));
        self.imp().entry_list.set_factory(Some(&entry_factory()));
        self.imp().store.replace(Some(store));
        self.imp().filter_model.replace(Some(filter_model));

        self.imp().search_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = detail)]
            self,
            move |entry| {
                *detail.imp().query.borrow_mut() = entry.text().trim().to_lowercase();
                if let Some(filter_model) = detail.imp().filter_model.borrow().as_ref() {
                    if let Some(filter) = filter_model.filter() {
                        filter.changed(gtk::FilterChange::Different);
                    }
                    detail.update_footer();
                }
            }
        ));

        self.update_footer();

        let controller = context.controller.clone();
        let tsv = dictionaries::tsv_path(info);
        let weak = self.downgrade();
        controller.run_background(
            move |_cancellable| dictionaries::load_entries(&tsv),
            move |result| {
                if let Some(detail) = weak.upgrade() {
                    detail.apply_entries(result);
                }
            },
        );
    }

    fn apply_entries(&self, result: Result<Vec<Entry>, String>) {
        match result {
            Ok(entries) => {
                self.imp().total.set(entries.len());
                self.imp()
                    .stack
                    .set_visible_child(self.imp().entry_scrolled.upcast_ref::<gtk::Widget>());
                if let Some(store) = self.imp().store.borrow().as_ref() {
                    append_chunk(self.downgrade(), store.clone(), Rc::new(entries), 0);
                }
                self.update_footer();
            }
            Err(error) => {
                self.imp().loading_page.set_title(&gettext("无法读取词库"));
                self.imp().loading_page.set_description(Some(&error));
                self.imp().footer_label.set_text(&error);
            }
        }
    }

    fn update_footer(&self) {
        let total = self.imp().total.get();
        let shown = self
            .imp()
            .filter_model
            .borrow()
            .as_ref()
            .map(|model| model.n_items() as usize)
            .unwrap_or(total);
        let query = self.imp().query.borrow();
        let text = if query.is_empty() {
            format!("{total} {}", gettext("条"))
        } else {
            format!("{shown} / {total} {}", gettext("条"))
        };
        self.imp().footer_label.set_text(&text);
    }
}

fn append_chunk(
    weak: glib::WeakRef<DictionaryDetail>,
    store: gio::ListStore,
    entries: Rc<Vec<Entry>>,
    start: usize,
) {
    let Some(detail) = weak.upgrade() else {
        return;
    };
    let end = (start + CHUNK).min(entries.len());
    for entry in &entries[start..end] {
        store.append(&glib::BoxedAnyObject::new(entry.clone()));
    }
    if end < entries.len() {
        glib::idle_add_local_once(move || append_chunk(weak, store, entries, end));
    } else {
        detail.update_footer();
    }
}

fn entry_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        item.set_child(Some(&EntryRowWidget::new()));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(row) = item.child().and_downcast::<EntryRowWidget>() else {
            return;
        };
        let Some(object) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
            return;
        };
        let entry = object.borrow::<Entry>();
        row.bind(&entry);
    });
    factory
}

// ---------------------------------------------------------------------------
// Entry row
// ---------------------------------------------------------------------------

mod entry_imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/entry-row.ui")]
    pub struct EntryRowWidget {
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub weight_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub copy_button: TemplateChild<gtk::Button>,
        pub surface: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for EntryRowWidget {
        const NAME: &'static str = "MiuniEntryRowWidget";
        type Type = super::EntryRowWidget;
        type ParentType = gtk::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl gtk::subclass::prelude::BoxImpl for EntryRowWidget {}
    impl ObjectImpl for EntryRowWidget {}
    impl WidgetImpl for EntryRowWidget {}
}

glib::wrapper! {
    pub struct EntryRowWidget(ObjectSubclass<entry_imp::EntryRowWidget>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl EntryRowWidget {
    pub fn new() -> Self {
        let row: Self = glib::Object::builder().build();
        row.imp().copy_button.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            row,
            move |_| {
                let text = this.imp().surface.borrow().clone();
                this.clipboard().set_text(&text);
                let _ =
                    this.activate_action("app.toast", Some(&gettext("已复制候选词").to_variant()));
            }
        ));
        row
    }

    fn bind(&self, entry: &Entry) {
        self.imp().title_label.set_text(&entry.surface);
        self.imp().subtitle_label.set_text(&entry.code);
        self.imp().surface.replace(entry.surface.clone());
        self.imp().weight_label.set_text(&entry.weight.to_string());
        self.imp().weight_label.set_tooltip_text(Some(&format!(
            "{} {}",
            gettext("权重"),
            entry.weight
        )));
    }
}

impl Default for EntryRowWidget {
    fn default() -> Self {
        Self::new()
    }
}
