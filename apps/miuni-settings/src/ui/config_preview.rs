//! Read-only TOML preview window, transient for the settings window.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{TextView, glib};

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/config-preview.ui")]
    pub struct ConfigPreview {
        #[template_child]
        pub text_view: TemplateChild<TextView>,
        #[template_child]
        pub close_button: TemplateChild<gtk::Button>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ConfigPreview {
        const NAME: &'static str = "MiuniConfigPreview";
        type Type = super::ConfigPreview;
        type ParentType = adw::Window;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl gtk::subclass::prelude::WindowImpl for ConfigPreview {}
    impl adw::subclass::prelude::AdwWindowImpl for ConfigPreview {}

    impl ObjectImpl for ConfigPreview {}
    impl WidgetImpl for ConfigPreview {}
}

glib::wrapper! {
    pub struct ConfigPreview(ObjectSubclass<imp::ConfigPreview>)
        @extends adw::Window, gtk::Window, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native,
        gtk::Root, gtk::ShortcutManager;
}

impl ConfigPreview {
    pub fn new(contents: &str) -> Self {
        let dialog: Self = glib::Object::builder().build();
        dialog.imp().text_view.buffer().set_text(contents);
        dialog.imp().close_button.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| dialog.close()
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            dialog,
            #[upgrade_or]
            gtk::glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape {
                    dialog.close();
                    gtk::glib::Propagation::Stop
                } else {
                    gtk::glib::Propagation::Proceed
                }
            }
        ));
        dialog.add_controller(keys);
        dialog
    }

    pub fn present_for(&self, parent: &impl IsA<gtk::Widget>) {
        if let Some(window) = parent
            .upcast_ref::<gtk::Widget>()
            .root()
            .and_downcast::<gtk::Window>()
        {
            self.set_transient_for(Some(&window));
        }
        self.present();
    }
}
