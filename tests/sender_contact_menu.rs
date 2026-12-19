//! The sender of the open message can be saved to contacts from the More
//! menu and from the menu of their name, which a click on the name or the
//! picture opens. Once saved, both menus open their contact instead. A click
//! on the line under the name still shows the message's details.
use i_slint_core::accessibility::AccessibleStringProperty;
use i_slint_core::item_tree::ItemRc;
use i_slint_core::window::WindowInner;
use slint::ComponentHandle;
use slint::platform::{
    Platform, PointerEventButton, WindowAdapter, WindowEvent,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::{cell::Cell, ops::ControlFlow, rc::Rc};

slint::slint! {
    #[edition = "1.19"]
    #[library_path(look) = "ui/looks/flectar"]
    import { AppTheme } from "../ui/design-system.slint";
    export { MotionSettings } from "../ui/design-system.slint";
    import { BoundReadingPane } from "../ui/reader-ui.slint";
    export { ReaderUi } from "../ui/reader-ui.slint";
    export { SenderContact } from "../ui/sender-contact.slint";

    export component SenderContactHarness inherits Window {
        // Tall enough for the whole More menu.
        width: 900px;
        height: 1400px;
        BoundReadingPane {
            width: parent.width;
            height: parent.height;
            full-width: true;
            window-width: root.width;
            list-navigation: false;
            show-avatars: true;
            accent: AppTheme.accent;
            accent-soft: AppTheme.accent-soft;
            border: AppTheme.border;
            border-subtle: AppTheme.border-subtle;
            control-bg: AppTheme.control-bg;
            heading: AppTheme.heading;
            muted-control-bg: AppTheme.muted-control-bg;
            muted-text: AppTheme.muted;
            secondary-text: AppTheme.secondary;
            surface: AppTheme.surface;
            surface-raised: AppTheme.surface-raised;
            title-color: AppTheme.title;
        }
    }
}

struct Headless;

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

/// The shown element labelled `label` in the window, or in its open popup.
fn find(window: &slint::Window, label: &str) -> Option<ItemRc> {
    let inner = WindowInner::from_pub(window);
    let mut roots = vec![ItemRc::new_root(inner.component())];
    roots.extend(
        inner
            .active_popups()
            .iter()
            .map(|popup| ItemRc::new_root(popup.component.clone())),
    );
    roots.into_iter().find_map(|root| {
        root.visit_descendants(|item| {
            if item.is_visible()
                && item
                    .accessible_string_property(AccessibleStringProperty::Label)
                    .as_deref()
                    == Some(label)
            {
                ControlFlow::Break(item.clone())
            } else {
                ControlFlow::Continue(())
            }
        })
    })
}

/// Click `item` with the left button, `dx` points from its start.
fn click_at(window: &slint::Window, item: &ItemRc, dx: f32) {
    let geometry = item.geometry();
    let start = item.map_to_window(geometry.origin);
    let position = slint::LogicalPosition::new(start.x + dx, start.y + geometry.height() / 2.0);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
    slint::platform::update_timers_and_animations();
}

/// Click the middle of `item`. Menu items in Slint 1.19 take clicks; they
/// have no default accessibility action.
fn click(window: &slint::Window, item: &ItemRc) {
    click_at(window, item, item.geometry().width() / 2.0);
}

fn close_popups(window: &slint::Window) {
    WindowInner::from_pub(window).close_all_popups();
    slint::platform::update_timers_and_animations();
}

fn open_more_menu(window: &slint::Window) {
    close_popups(window);
    let more = find(window, "More message actions").expect("the reader's More button");
    click(window, &more);
}

#[test]
fn the_sender_is_saved_and_then_opened_from_either_menu() {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let ui = SenderContactHarness::new().unwrap();
    ui.global::<MotionSettings>().set_enabled(false);
    let reader = ui.global::<ReaderUi>();
    reader.set_selected_sender("Ada Lovelace".into());
    reader.set_selected_address("ada@lovelace.example".into());
    reader.set_selected_subject("Notes on the engine".into());
    reader.set_selected_to("me@home.example".into());
    let sender = ui.global::<SenderContact>();
    sender.set_available(true);
    let added = Rc::new(Cell::new(0));
    let opened = Rc::new(Cell::new(0));
    let count = Rc::clone(&added);
    sender.on_add(move |name, address| {
        assert_eq!(
            (name.as_str(), address.as_str()),
            ("Ada Lovelace", "ada@lovelace.example")
        );
        count.set(count.get() + 1);
    });
    let count = Rc::clone(&opened);
    sender.on_open(move |address| {
        assert_eq!(address, "ada@lovelace.example");
        count.set(count.get() + 1);
    });
    ui.show().unwrap();
    slint::platform::update_timers_and_animations();
    let window = ui.window();

    // The More menu offers it beside blocking the sender.
    open_more_menu(window);
    let entry = find(window, "Add sender to contacts").expect("the More menu offers it");
    assert!(find(window, "Block sender…").is_some());
    click(window, &entry);
    assert_eq!(added.get(), 1);

    // A click on the sender's name opens their menu, with it first.
    close_popups(window);
    let name = find(window, "Actions for Ada Lovelace").expect("the sender's name");
    click_at(window, &name, 4.0);
    assert!(find(window, "Copy email address").is_some());
    assert!(find(window, "From").is_none(), "not the message's details");
    let entry = find(window, "Add to contacts").expect("the sender menu offers it");
    click(window, &entry);
    assert_eq!(added.get(), 2);

    // Once they are saved, both menus open their contact instead.
    sender.set_saved(true);
    open_more_menu(window);
    assert!(find(window, "Add sender to contacts").is_none());
    let entry = find(window, "Open sender in contacts").expect("the More menu opens it");
    click(window, &entry);
    close_popups(window);
    let name = find(window, "Actions for Ada Lovelace").unwrap();
    click_at(window, &name, 4.0);
    assert!(find(window, "Add to contacts").is_none());
    let entry = find(window, "Open in contacts").expect("the sender menu opens it");
    click(window, &entry);
    assert_eq!((added.get(), opened.get()), (2, 2));

    // The line under the name still shows who the message went to.
    close_popups(window);
    let details = find(window, "ada@lovelace.example · to me@home.example")
        .expect("the line under the sender's name");
    click_at(window, &details, 4.0);
    assert!(find(window, "From").is_some(), "the message's details");
    assert!(find(window, "Copy email address").is_none());
}

#[test]
fn a_draft_or_a_sender_who_cant_be_saved_offers_nothing() {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let ui = SenderContactHarness::new().unwrap();
    ui.global::<MotionSettings>().set_enabled(false);
    let reader = ui.global::<ReaderUi>();
    reader.set_selected_sender("Ada Lovelace".into());
    reader.set_selected_address("ada@lovelace.example".into());
    reader.set_selected_subject("Notes on the engine".into());
    ui.global::<SenderContact>().set_available(true);
    reader.set_selected_is_draft(true);
    ui.show().unwrap();
    slint::platform::update_timers_and_animations();
    let window = ui.window();

    open_more_menu(window);
    assert!(find(window, "Continue editing").is_some());
    assert!(find(window, "Add sender to contacts").is_none());

    // One's own message, or a sender with no address to keep.
    reader.set_selected_is_draft(false);
    ui.global::<SenderContact>().set_available(false);
    open_more_menu(window);
    assert!(find(window, "Block sender…").is_some());
    assert!(find(window, "Add sender to contacts").is_none());
    close_popups(window);
    let name = find(window, "Actions for Ada Lovelace").unwrap();
    click_at(window, &name, 4.0);
    assert!(find(window, "Copy email address").is_some());
    assert!(find(window, "Add to contacts").is_none());
}
