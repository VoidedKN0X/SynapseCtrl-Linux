// SPDX-License-Identifier: GPL-3.0-only
//! Errors in plain words, the same everywhere (Errors.kt).

use crate::api::ApiError;
use crate::data::servers::Locked;
use crate::data::session;
use crate::i18n::{f, t};

/// A message for `e` the user can act on. `host` names the server in the message.
pub fn error_message(e: &ApiError, host: &str) -> String {
    let base = match e {
        ApiError::Unreachable(_) => f("Can't reach {a0}. Check the address and that your phone is on a network that can reach it.", &[("a0", &host)]),
        ApiError::UntrustedCertificate => f("The certificate of {a0} isn't trusted.", &[("a0", &host)]),
        ApiError::PinMismatch => f("{a0} presents a different certificate from the one you trusted. SynapseCtrl stopped connecting to protect your access token.", &[("a0", &host)]),
        ApiError::BadLogin(_) => t("Wrong username or password, or the server refused the login.").into(),
        ApiError::Unauthorized(_) => t("The access token doesn't work any more (logged out or expired). Sign in again.").into(),
        ApiError::NotAdmin => t("This account isn't a server admin. Make it one on the server (see the README), or sign in with an admin account.").into(),
        ApiError::AdminApiUnavailable(code) => f("{a0} answers, but not on /_synapse/admin (HTTP {a1}). If you restricted the admin API to your network, use Synapse's LAN address here, like http://192.168.1.20:8008.", &[("a0", &host), ("a1", code)]),
        ApiError::NoPasswordLogin => f("{a0} doesn't offer password login (it may use single sign-on or Matrix Authentication Service). Paste an access token from an admin account instead.", &[("a0", &host)]),
        ApiError::Forbidden(_) => t("Synapse refused this request.").into(),
        ApiError::NotSynapse => f("{a0} answered, but not like Synapse. Check the address: it should be where Synapse itself answers.", &[("a0", &host)]),
        ApiError::NotFound(_) => t("Not found: it may have been deleted already.").into(),
        ApiError::RateLimited => t("Synapse is rate-limiting these requests. Wait a moment and try again.").into(),
        ApiError::Redirect(None) => f("{a0} answered with a redirect. SynapseCtrl never follows redirects, so enter the address Synapse actually answers on (often its https:// address).", &[("a0", &host)]),
        ApiError::Redirect(Some(to)) => f("{a0} redirects to {a1}. SynapseCtrl never follows redirects, so enter that address instead (often the https:// one).", &[("a0", &host), ("a1", to)]),
        ApiError::CleartextRefused => f("SynapseCtrl won't use plain HTTP for {a0}: it's only allowed for addresses on your own network, with the server's HTTP switch on.", &[("a0", &host)]),
        ApiError::ReadOnly => t("This server is in read-only mode, so nothing was changed. Turn read-only mode off to make changes.").into(),
        ApiError::Cancelled => t("Cancelled: the change wasn't confirmed with your fingerprint or app PIN, so nothing was sent.").into(),
        ApiError::Server(code, _) => f("Synapse returned an error ({a0}).", &[("a0", code)]),
        ApiError::Locked => t("SynapseCtrl is locked. Unlock it and try again.").into(),
    };
    // Synapse's own wording helps for refused and failed requests; network errors' detail is noise.
    let detail = match e {
        ApiError::Forbidden(d) | ApiError::Server(_, d) | ApiError::BadLogin(d) | ApiError::NotFound(d) => d.clone().filter(|d| !d.trim().is_empty()),
        _ => None,
    };
    match detail {
        Some(d) => f("{a0}\n\n{a1}", &[("a0", &base), ("a1", &d)]),
        None => base,
    }
}

/// The failure `err` in plain words, for the active server. Never shows a raw network error.
pub fn humanize(err: &anyhow::Error) -> String {
    if err.downcast_ref::<Locked>().is_some() {
        return t("SynapseCtrl is locked. Unlock it and try again.").into();
    }
    if let Some(m) = err.downcast_ref::<Message>() {
        return m.0.clone();
    }
    if let Some(e) = err.downcast_ref::<ApiError>() {
        return error_message(e, &session::active().map(|s| s.host()).unwrap_or_default());
    }
    t("Something went wrong.").into()
}

/// An error whose text is already meant for people (shown as is).
#[derive(Debug)]
pub struct Message(pub String);
impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Message {}

thread_local! {
    static FEEDBACK: std::cell::RefCell<Option<gtk::gio::DBusProxy>> = const { std::cell::RefCell::new(None) };
}

/// A light tick through feedbackd (Android's haptic feedback): "button-pressed" or "button-released".
pub fn haptic(event: &'static str) {
    use gtk::{gio, glib};
    use gtk::prelude::*;
    let have = FEEDBACK.with(|f| f.borrow().clone());
    let send = move |p: &gio::DBusProxy| {
        let hints = glib::VariantDict::new(None).end();
        p.call("TriggerFeedback", Some(&(crate::app_id(), event, hints, -1i32).to_variant()), gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE, |_| {});
    };
    match have {
        Some(p) => send(&p),
        None => {
            gio::DBusProxy::for_bus(gio::BusType::Session, gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES | gio::DBusProxyFlags::DO_NOT_CONNECT_SIGNALS, None, "org.sigxcpu.Feedback", "/org/sigxcpu/Feedback", "org.sigxcpu.Feedback", gio::Cancellable::NONE, move |r| {
                if let Ok(p) = r {
                    send(&p);
                    FEEDBACK.with(|f| f.replace(Some(p)));
                }
            });
        }
    }
}
