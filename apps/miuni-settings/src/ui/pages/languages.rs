//! Languages: three customizable input modes, internal slots and switch bindings.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::glib;

use crate::ui::controller::{AppContext, SettingsController};
use crate::ui::labels;
use crate::ui::page::SettingsPage;
use crate::ui::row;

const PROFILE_KIND_PATHS: [&str; 3] = ["profiles.1.kind", "profiles.2.kind", "profiles.3.kind"];
const PROFILE_LANGUAGE_PATHS: [&str; 3] = [
    "profiles.1.languages",
    "profiles.2.languages",
    "profiles.3.languages",
];

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/languages.ui")]
    pub struct LanguagesPage {
        #[template_child]
        pub profile_1_kind: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub profile_1_languages: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub profile_2_kind: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub profile_2_languages: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub profile_3_kind: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub profile_3_languages: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub shift_tap_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub mode_bindings_row: TemplateChild<adw::ExpanderRow>,
        #[template_child]
        pub add_mode_binding_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub bindings_row: TemplateChild<adw::ExpanderRow>,
        #[template_child]
        pub add_binding_button: TemplateChild<gtk::Button>,
        pub controller: RefCell<Option<SettingsController>>,
        pub mode_binding_rows: RefCell<Vec<adw::ActionRow>>,
        pub binding_rows: RefCell<Vec<adw::ActionRow>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LanguagesPage {
        const NAME: &'static str = "MiuniLanguagesPage";
        type Type = super::LanguagesPage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl adw::subclass::prelude::PreferencesPageImpl for LanguagesPage {}

    impl ObjectImpl for LanguagesPage {}
    impl WidgetImpl for LanguagesPage {}
}

glib::wrapper! {
    pub struct LanguagesPage(ObjectSubclass<imp::LanguagesPage>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn profile_kind_options() -> Vec<(&'static str, String)> {
    vec![
        ("1+1", labels::assembly_mode_name("1+1")),
        ("1+1+1", labels::assembly_mode_name("1+1+1")),
        ("2+1", labels::assembly_mode_name("2+1")),
        ("mixed", labels::assembly_mode_name("mixed")),
    ]
}

fn parse_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

impl LanguagesPage {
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
            .expect("languages controller")
    }

    fn setup(&self, context: &Rc<AppContext>) {
        let controller = context.controller.clone();
        self.imp().controller.replace(Some(controller.clone()));
        let imp = self.imp();

        let profile_rows = [
            (&imp.profile_1_kind, &imp.profile_1_languages),
            (&imp.profile_2_kind, &imp.profile_2_languages),
            (&imp.profile_3_kind, &imp.profile_3_languages),
        ];
        for (index, (kind_row, languages_row)) in profile_rows.into_iter().enumerate() {
            let kind_path = PROFILE_KIND_PATHS[index];
            let languages_path = PROFILE_LANGUAGE_PATHS[index];
            labels::apply_row(&**kind_row, kind_path);
            let options = profile_kind_options();
            let option_labels: Vec<&str> =
                options.iter().map(|(_, label)| label.as_str()).collect();
            kind_row.set_model(Some(&gtk::StringList::new(&option_labels)));
            refresh_profile_kind(kind_row, &controller, kind_path, &options);
            kind_row.connect_selected_notify(glib::clone!(
                #[weak]
                controller,
                move |row| {
                    let value = options
                        .get(row.selected() as usize)
                        .map(|(value, _)| *value)
                        .unwrap_or("mixed");
                    if controller.get_text(kind_path) == value {
                        return;
                    }
                    let _ = controller.set_text(kind_path, value);
                    let mut languages = controller.get_list(languages_path);
                    let target = match value {
                        "1+1" => Some(2),
                        "1+1+1" | "2+1" => Some(3),
                        _ => None,
                    };
                    if let Some(target) = target {
                        while languages.len() < target {
                            let next = languages.last().cloned().unwrap_or_else(|| "en".to_owned());
                            languages.push(next);
                        }
                        languages.truncate(target);
                    }
                    if controller.get_list(languages_path) != languages {
                        let _ = controller.set_list(languages_path, languages);
                    }
                }
            ));
            labels::apply_row(&**languages_row, languages_path);
            refresh_profile_languages(languages_row, &controller, languages_path);
            languages_row.connect_apply(glib::clone!(
                #[weak]
                controller,
                move |row| {
                    let languages = parse_list(&row.text());
                    if controller.get_list(languages_path) != languages {
                        controller.set_list(languages_path, languages);
                    }
                }
            ));
        }

        row::bind_combo(
            &imp.shift_tap_row,
            &controller,
            "slots.shift_tap",
            vec![
                ("forward", labels::shift_tap_name("forward")),
                ("swallow", labels::shift_tap_name("swallow")),
            ],
        );

        imp.add_mode_binding_button.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.add_binding(
                "profiles.bindings",
                &gettext("添加模式切换绑定"),
                &gettext("例如 ctrl+space=cycle")
            )
        ));
        imp.add_binding_button.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.add_binding(
                "slots.bindings",
                &gettext("添加槽位切换绑定"),
                &gettext("例如 shift-tap=cycle")
            )
        ));

        self.refresh();
    }

    fn reload_binding_list(
        &self,
        path: &'static str,
        expander: &adw::ExpanderRow,
        row_store: &RefCell<Vec<adw::ActionRow>>,
    ) {
        for row in row_store.borrow_mut().drain(..) {
            expander.remove(&row);
        }
        let bindings = self.controller().get_list(path);
        expander.set_subtitle(&format!("{} {}", bindings.len(), gettext("条")));
        for binding in bindings {
            let row = adw::ActionRow::builder().title(&binding).build();
            let delete = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .valign(gtk::Align::Center)
                .tooltip_text(gettext("删除这条绑定"))
                .css_classes(["flat"])
                .build();
            delete.update_property(&[gtk::accessible::Property::Label(&gettext("删除绑定"))]);
            delete.connect_clicked(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_| page.delete_binding(path, &binding)
            ));
            row.add_suffix(&delete);
            expander.add_row(&row);
            row_store.borrow_mut().push(row);
        }
    }

    fn delete_binding(&self, path: &'static str, binding: &str) {
        let controller = self.controller();
        let mut bindings = controller.get_list(path);
        bindings.retain(|item| item != binding);
        if bindings.is_empty() {
            controller.toast(gettext("至少保留一条切换绑定"), false);
            return;
        }
        if controller.set_list(path, bindings) {
            self.reload_bindings();
            self.controller()
                .toast(format!("{} {}", gettext("已删除"), binding), true);
        }
    }

    fn add_binding(&self, path: &'static str, heading: &str, body: &str) {
        let placeholder = if path == "profiles.bindings" {
            "ctrl+space=cycle"
        } else {
            "shift-tap=cycle"
        };
        let entry = gtk::Entry::builder()
            .placeholder_text(placeholder)
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::builder()
            .heading(heading)
            .body(body)
            .extra_child(&entry)
            .build();
        dialog.add_response("cancel", &gettext("取消"));
        dialog.add_response("add", &gettext("添加"));
        dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("add"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, response| {
                    if response != "add" {
                        return;
                    }
                    let text = entry.text().to_string();
                    let text = text.trim();
                    if text.is_empty() {
                        return;
                    }
                    let controller = page.controller();
                    let mut bindings = controller.get_list(path);
                    if bindings.iter().any(|item| item == text) {
                        controller.toast(gettext("这条绑定已经存在"), false);
                        return;
                    }
                    bindings.push(text.to_owned());
                    if controller.set_list(path, bindings) {
                        page.reload_bindings();
                        controller.toast(gettext("已添加绑定"), false);
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }

    fn reload_bindings(&self) {
        let imp = self.imp();
        self.reload_binding_list(
            "profiles.bindings",
            &imp.mode_bindings_row,
            &imp.mode_binding_rows,
        );
        self.reload_binding_list("slots.bindings", &imp.bindings_row, &imp.binding_rows);
    }
}

fn refresh_profile_languages(row: &adw::EntryRow, controller: &SettingsController, path: &str) {
    let text = controller.get_list(path).join(", ");
    if row.text() != text {
        row.set_text(&text);
    }
}

fn refresh_profile_kind(
    row: &adw::ComboRow,
    controller: &SettingsController,
    path: &str,
    options: &[(&'static str, String)],
) {
    let current = controller.get_text(path);
    let index = options
        .iter()
        .position(|(value, _)| *value == current)
        .unwrap_or(0) as u32;
    if row.selected() != index {
        row.set_selected(index);
    }
}

impl SettingsPage for LanguagesPage {
    fn refresh(&self) {
        let controller = self.controller();
        let imp = self.imp();
        let profile_rows = [
            (&imp.profile_1_kind, &imp.profile_1_languages),
            (&imp.profile_2_kind, &imp.profile_2_languages),
            (&imp.profile_3_kind, &imp.profile_3_languages),
        ];
        for (index, (kind_row, languages_row)) in profile_rows.into_iter().enumerate() {
            let options = profile_kind_options();
            refresh_profile_kind(kind_row, &controller, PROFILE_KIND_PATHS[index], &options);
            refresh_profile_languages(languages_row, &controller, PROFILE_LANGUAGE_PATHS[index]);
        }
        row::refresh_combo(
            &imp.shift_tap_row,
            &controller,
            "slots.shift_tap",
            &[
                ("forward", labels::shift_tap_name("forward")),
                ("swallow", labels::shift_tap_name("swallow")),
            ],
        );
        self.reload_bindings();
    }
}
