//! Saving the sender of the open message to contacts in one step, from the
//! message's menu or the menu of its sender. Their name and address become
//! a contact of the message's account (`Core::add_sender_contact`), and
//! once they are saved the same menus open their contact in Contacts.

use super::*;
use std::future::Future;

struct Controller {
    app: slint::Weak<AppWindow>,
    state: Rc<RefCell<InboxState>>,
    runtime: tokio::runtime::Handle,
}

/// The sender of the message a reader shows, as the menus save them.
#[derive(Clone)]
struct Sender {
    account_id: i64,
    name: String,
    address: String,
    /// Their saved contact, once it is found.
    contact: Option<i64>,
}

thread_local! {
    static CONTROLLER: RefCell<Option<Rc<Controller>>> = const { RefCell::new(None) };
    /// The sender of the message each reader shows, while they can be saved.
    static SHOWN: PerReader<Sender> = const { PerReader::new() };
}

fn controller() -> Option<Rc<Controller>> {
    CONTROLLER.with(|slot| slot.borrow().clone())
}

fn shown(key: ReaderKey) -> Option<Sender> {
    SHOWN.with(|shown| shown.get(key))
}

pub(super) fn install(
    app: &AppWindow,
    state: &Rc<RefCell<InboxState>>,
    runtime: &tokio::runtime::Handle,
) {
    CONTROLLER.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(Controller {
            app: app.as_weak(),
            state: Rc::clone(state),
            runtime: runtime.clone(),
        }));
    });
    attach(&ReaderRef::main(app));
}

/// Save the sender of the message a reader shows, or open their contact.
pub(super) fn attach(reader: &ReaderRef) {
    let ui = reader.global::<SenderContact>();
    let host = reader.host();
    ui.on_add(move || {
        if let Some(controller) = controller() {
            controller.add(&host);
        }
    });
    let host = reader.host();
    ui.on_open(move || open(&host));
}

/// Offer to save the sender of the message the reader shows, and find
/// whether they are saved already.
pub(super) fn project(reader: &ReaderRef, email: &MailMessage, draft: bool) {
    let controller = controller();
    let own = controller
        .as_ref()
        .map(|controller| controller.own_addresses())
        .unwrap_or_default();
    if !offered(&email.address, draft, email.is_outgoing, &own) {
        clear(reader);
        return;
    }
    let key = reader.key();
    let address = email.address.trim().to_owned();
    // The same sender shown again keeps what was found of them while it is
    // looked up again, so the menus don't change under the pointer.
    let contact = shown(key)
        .filter(|sender| sender.address.eq_ignore_ascii_case(&address))
        .and_then(|sender| sender.contact);
    SHOWN.with(|shown| {
        shown.set(
            key,
            Sender {
                account_id: email.account_id,
                name: email.sender.clone(),
                address,
                contact,
            },
        );
    });
    let ui = reader.global::<SenderContact>();
    ui.set_available(true);
    ui.set_saved(contact.is_some());
    if let Some(controller) = controller {
        controller.look_up(&reader.host());
    }
}

/// The reader shows no message, or one whose sender can't be saved.
pub(super) fn clear(reader: &ReaderRef) {
    SHOWN.with(|shown| shown.remove(reader.key()));
    let ui = reader.global::<SenderContact>();
    ui.set_available(false);
    ui.set_saved(false);
}

/// A reader's window closed.
#[cfg(desktop)]
pub(super) fn forget(key: ReaderKey) {
    SHOWN.with(|shown| shown.remove(key));
}

/// The contacts changed: the senders shown may be saved now, or no longer.
pub(super) fn refresh() {
    let Some(controller) = controller() else {
        return;
    };
    for key in SHOWN.with(PerReader::keys) {
        if let Some(host) = key.host(&controller.app) {
            controller.look_up(&host);
        }
    }
}

/// Whether the sender of a message can be saved as a contact: it isn't a
/// draft, and someone else sent it, from an address a contact can keep.
fn offered(address: &str, draft: bool, outgoing: bool, own: &[String]) -> bool {
    let address = address.trim();
    !draft
        && !outgoing
        && flectar_mail_core::carddav::vcard::usable_email(address)
        && !own.iter().any(|own| own.trim().eq_ignore_ascii_case(address))
}

/// Keep `contact` as what `address` is saved as, in the reader if it still
/// shows them.
fn found(reader: &ReaderRef, address: &str, contact: Option<i64>) {
    let shows = SHOWN.with(|shown| {
        shown.with(reader.key(), |sender| match sender {
            Some(sender) if sender.address.eq_ignore_ascii_case(address) => {
                sender.contact = contact;
                true
            }
            _ => false,
        })
    });
    if shows {
        reader.global::<SenderContact>().set_saved(contact.is_some());
    }
}

/// Contacts, on the contact of the sender a reader shows, in the main window.
fn open(host: &ReaderHost) {
    let Some(reader) = host.upgrade() else {
        return;
    };
    let Some(Sender {
        address,
        contact: Some(id),
        ..
    }) = shown(host.key())
    else {
        return;
    };
    let Ok(id) = i32::try_from(id) else {
        return;
    };
    reader.raise_main();
    reader.app().invoke_show_contact(id, address.into());
}

impl Controller {
    fn core(&self) -> Option<CoreMailSource> {
        self.state.borrow().core.clone()
    }

    /// The addresses of the user's own accounts, whose mail is never from
    /// someone to save.
    fn own_addresses(&self) -> Vec<String> {
        self.state
            .borrow()
            .connected_accounts
            .iter()
            .map(|account| account.email.clone())
            .collect()
    }

    /// Find whether the sender a reader shows is a saved contact.
    fn look_up(&self, host: &ReaderHost) {
        let (Some(sender), Some(core)) = (shown(host.key()), self.core()) else {
            return;
        };
        let address = sender.address;
        self.spawn(
            host,
            {
                let address = address.clone();
                async move {
                    let mut saved = core.saved_contacts_with(vec![address.clone()]).await?;
                    Ok(saved.remove(&address.to_ascii_lowercase()))
                }
            },
            move |reader, result| {
                if let Ok(contact) = result {
                    found(&reader, &address, contact);
                }
            },
        );
    }

    /// Save the sender a reader shows as a contact of the message's account.
    fn add(&self, host: &ReaderHost) {
        let (Some(sender), Some(core)) = (shown(host.key()), self.core()) else {
            return;
        };
        if sender.contact.is_some() {
            return;
        }
        self.spawn(
            host,
            async move {
                core.add_sender_contact(sender.account_id, &sender.name, &sender.address)
                    .await
                    .map(|contact| (sender.address, contact.id))
            },
            |reader, result| match result {
                Ok((address, id)) => {
                    // Every reader showing them offers their contact now.
                    crate::reader_host::for_each_reader(reader.app(), |reader| {
                        found(reader, &address, Some(id));
                    });
                    crate::undo::tell(reader.app(), UiMessage::plain("Saved to contacts."));
                }
                Err(error) => crate::undo::tell(
                    reader.app(),
                    UiMessage::detail("Could not save contact: {}", error),
                ),
            },
        );
    }

    /// Run `work` on the runtime and `apply` its result to the reader on the
    /// UI thread, while its window is open.
    fn spawn<T: Send + 'static>(
        &self,
        host: &ReaderHost,
        work: impl Future<Output = Result<T, String>> + Send + 'static,
        apply: impl FnOnce(ReaderRef, Result<T, String>) + 'static,
    ) {
        let host = host.clone();
        let task = self.runtime.spawn(work);
        let abort = task.abort_handle();
        if slint::spawn_local(async move {
            let result = task.await.unwrap_or_else(|error| Err(error.to_string()));
            if let Some(reader) = host.upgrade() {
                apply(reader, result);
            }
        })
        .is_err()
        {
            abort.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::offered;

    #[test]
    fn a_sender_is_offered_unless_the_message_is_ones_own() {
        let own = vec!["me@home.example".to_owned()];
        assert!(offered("ada@lovelace.example", false, false, &own));
        assert!(offered(" Ada@Lovelace.example ", false, false, &own));
        // A draft, and mail one sent, are from oneself.
        assert!(!offered("ada@lovelace.example", true, false, &own));
        assert!(!offered("ada@lovelace.example", false, true, &own));
        // So is mail from the address of another of one's accounts.
        assert!(!offered("Me@Home.example", false, false, &own));
    }

    #[test]
    fn a_sender_without_a_usable_address_is_not_offered() {
        for address in ["", "  ", "Ada Lovelace", "ada@", "ada lovelace@example.example"] {
            assert!(!offered(address, false, false, &[]), "{address:?}");
        }
    }
}
