//! Advanced: decoder weights, reload and debug switches.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;

use crate::ui::config_preview::ConfigPreview;
use crate::ui::controller::{AppContext, SettingsController};
use crate::ui::page::SettingsPage;
use crate::ui::row;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/advanced.ui")]
    pub struct AdvancedPage {
        #[template_child]
        pub anti_mistouch_enabled_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub max_candidates_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub language_weight_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub switch_penalty_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub partial_penalty_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub prior_weight_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub span_evidence_weight_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub reload_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub verbose_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub demo_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub preview_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub open_config_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub open_folder_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub defaults_row: TemplateChild<adw::ActionRow>,
        pub controller: RefCell<Option<SettingsController>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AdvancedPage {
        const NAME: &'static str = "MiuniAdvancedPage";
        type Type = super::AdvancedPage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl adw::subclass::prelude::PreferencesPageImpl for AdvancedPage {}

    impl ObjectImpl for AdvancedPage {}
    impl WidgetImpl for AdvancedPage {}
}

glib::wrapper! {
    pub struct AdvancedPage(ObjectSubclass<imp::AdvancedPage>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl AdvancedPage {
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
            .expect("advanced controller")
    }

    fn setup(&self, context: &Rc<AppContext>) {
        let controller = context.controller.clone();
        self.imp().controller.replace(Some(controller.clone()));
        let imp = self.imp();

        row::bind_switch(
            &imp.anti_mistouch_enabled_row,
            &controller,
            "anti_mistouch.enabled",
        );
        row::bind_spin(
            &imp.max_candidates_row,
            &controller,
            "composition.max_candidates",
        );
        row::bind_spin(
            &imp.language_weight_row,
            &controller,
            "composition.language_weight",
        );
        row::bind_spin(
            &imp.switch_penalty_row,
            &controller,
            "composition.switch_penalty",
        );
        row::bind_spin(
            &imp.partial_penalty_row,
            &controller,
            "composition.partial_penalty",
        );
        row::bind_spin(
            &imp.prior_weight_row,
            &controller,
            "composition.prior_weight",
        );
        row::bind_spin(
            &imp.span_evidence_weight_row,
            &controller,
            "composition.span_evidence_weight",
        );
        row::bind_switch(&imp.reload_row, &controller, "reload.enabled");
        row::bind_switch(&imp.verbose_row, &controller, "debug.verbose");
        row::bind_switch(&imp.demo_row, &controller, "debug.demo");

        imp.preview_row.connect_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                ConfigPreview::new(&page.controller().to_toml()).present_for(&page);
            }
        ));
        imp.open_config_row.connect_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.open_config()
        ));
        imp.open_folder_row.connect_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.open_folder()
        ));
        imp.defaults_row.connect_activated(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| {
                let _ = page.activate_action("app.reset", None);
            }
        ));

        self.refresh();
    }

    fn open_config(&self) {
        let path = std::path::PathBuf::from(self.controller().path());
        let result = if path.exists() {
            crate::platform::files::open_file(&path)
        } else {
            crate::platform::files::open_folder(path.parent().unwrap_or(std::path::Path::new(".")))
        };
        if let Err(error) = result {
            self.controller().toast(error, false);
        }
    }

    fn open_folder(&self) {
        let path = std::path::PathBuf::from(self.controller().path());
        if let Err(error) =
            crate::platform::files::open_folder(path.parent().unwrap_or(std::path::Path::new(".")))
        {
            self.controller().toast(error, false);
        }
    }
}

impl SettingsPage for AdvancedPage {
    fn refresh(&self) {
        let controller = self.controller();
        let imp = self.imp();
        row::refresh_switch(
            &imp.anti_mistouch_enabled_row,
            &controller,
            "anti_mistouch.enabled",
        );
        for (row, path) in [
            (&imp.max_candidates_row, "composition.max_candidates"),
            (&imp.language_weight_row, "composition.language_weight"),
            (&imp.switch_penalty_row, "composition.switch_penalty"),
            (&imp.partial_penalty_row, "composition.partial_penalty"),
            (&imp.prior_weight_row, "composition.prior_weight"),
            (
                &imp.span_evidence_weight_row,
                "composition.span_evidence_weight",
            ),
        ] {
            row::refresh_spin(row, &controller, path);
        }
        row::refresh_switch(&imp.reload_row, &controller, "reload.enabled");
        row::refresh_switch(&imp.verbose_row, &controller, "debug.verbose");
        row::refresh_switch(&imp.demo_row, &controller, "debug.demo");
    }
}
