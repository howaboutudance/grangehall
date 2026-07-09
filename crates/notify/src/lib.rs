// SPDX-License-Identifier: AGPL-3.0-only

//! Notifications: the channel-abstracted `Mailer` trait and the Run 1
//! console/log implementation (IMPLEMENTATION_PLAN §2). A real provider
//! is a later drop-in behind the same trait; magic links print to the
//! server log in dev.
//!
//! Message *content* for the RSVP flow lives here too, so the wording and
//! the links stay in one place and the server only decides when to send.

use async_trait::async_trait;

/// One outbound email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Email {
    pub to: String,
    pub subject: String,
    pub body: String,
}

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    /// The provider refused or failed to accept the message.
    #[error("send failed: {0}")]
    Send(String),
}

/// Channel-abstracted email delivery (DESIGN §4 Notifications).
#[async_trait]
pub trait Mailer: Send + Sync {
    async fn send(&self, email: &Email) -> Result<(), MailError>;
}

/// Run 1 implementation: writes the email to the server log. The E2E
/// suite greps container logs for the `magic-link` marker lines.
#[derive(Debug, Clone, Default)]
pub struct ConsoleMailer;

#[async_trait]
impl Mailer for ConsoleMailer {
    async fn send(&self, email: &Email) -> Result<(), MailError> {
        tracing::info!(
            to = %email.to,
            subject = %email.subject,
            "outbound email (console mailer)"
        );
        // The body carries the magic link; print it whole so a human (or
        // the E2E harness) can follow it from the log.
        println!(
            "=== EMAIL to={} subject={:?}\n{}\n=== END EMAIL",
            email.to, email.subject, email.body
        );
        Ok(())
    }
}

/// The RSVP confirmation email: carries the single-use confirm link
/// (DESIGN §6.2 — an RSVP is pending until this link is followed).
pub fn confirmation_email(
    to: &str,
    event_title: &str,
    base_url: &str,
    confirm_token: &str,
) -> Email {
    let url = format!(
        "{}/rsvp/confirm?token={confirm_token}",
        base_url.trim_end_matches('/')
    );
    Email {
        to: to.to_owned(),
        subject: format!("Confirm your RSVP — {event_title}"),
        body: format!(
            "You (or someone using this address) RSVP'd to \"{event_title}\".\n\
             \n\
             Confirm your RSVP by opening this link:\n\
             magic-link {url}\n\
             \n\
             If this wasn't you, ignore this message and the RSVP will\n\
             expire on its own."
        ),
    }
}

/// The self-service edit email: carries a fresh single-use edit link.
pub fn edit_link_email(to: &str, event_title: &str, base_url: &str, edit_token: &str) -> Email {
    let url = format!(
        "{}/rsvp/manage?token={edit_token}",
        base_url.trim_end_matches('/')
    );
    Email {
        to: to.to_owned(),
        subject: format!("Manage your RSVP — {event_title}"),
        body: format!(
            "Use this link to view, change, or cancel your RSVP to\n\
             \"{event_title}\":\n\
             magic-link {url}\n\
             \n\
             The link is single-use; managing your RSVP issues a new one."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_carries_the_token_link() {
        let email = confirmation_email(
            "a@example.org",
            "Open Mic",
            "http://localhost:8080/",
            "tok123",
        );
        assert_eq!(email.to, "a@example.org");
        assert!(
            email
                .body
                .contains("magic-link http://localhost:8080/rsvp/confirm?token=tok123")
        );
    }

    #[test]
    fn edit_link_carries_the_token_link() {
        let email = edit_link_email(
            "a@example.org",
            "Open Mic",
            "http://localhost:8080",
            "tok456",
        );
        assert!(
            email
                .body
                .contains("magic-link http://localhost:8080/rsvp/manage?token=tok456")
        );
    }
}
