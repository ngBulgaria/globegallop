//! Sending sign-in emails over SMTP. In development the SMTP server is
//! Mailpit (docker compose `dev` profile), which catches every message and
//! shows it at http://localhost:8025; in production our own mail server (`mail/`).
//! Each site sends from its own address (M30 C: `MAIL_FROM`, `AIRACE_MAIL_FROM`).
//! Never log an address or a message body: errors are logged by kind only.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use lettre::message::Mailbox;
use lettre::message::header::ContentType;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use tracing::warn;

use crate::config::{Smtp, SmtpTls};
use crate::locks::lock;
use crate::sites::Site;

/// A message as the test inbox keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mail {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub body: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MailError {
    /// No SMTP server configured: sign-in is off.
    Disabled,
    /// The address or sender could not be used.
    BadAddress,
    /// The SMTP server could not be reached or refused the message.
    Failed,
}

/// Each step of sending; the whole request has 30 s.
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct Mailer {
    transport: Transport,
    /// The game's sender, airace.fun's.
    from: [Mailbox; 2],
}

#[derive(Clone)]
enum Transport {
    Smtp(Box<AsyncSmtpTransport<Tokio1Executor>>),
    Disabled,
    /// Keeps messages in memory (tests).
    Memory(Arc<Mutex<Vec<Mail>>>),
}

/// The test senders.
const GAME_FROM: &str = "Globe Gallop <no-reply@localhost>";
const AIRACE_FROM: &str = "airace.fun <no-reply@airace.localhost>";

impl Mailer {
    /// From the config; disabled without `SMTP_HOST`. airace.fun sends from
    /// `airace_from`, or else from `from` too.
    pub fn from_config(
        smtp: Option<&Smtp>,
        from: &str,
        airace_from: Option<&str>,
    ) -> Result<Self, String> {
        let mailbox = |text: &str, name: &str| {
            text.parse::<Mailbox>()
                .map_err(|_| format!("invalid {name}"))
        };
        let from = [
            mailbox(from, "MAIL_FROM")?,
            mailbox(airace_from.unwrap_or(from), "AIRACE_MAIL_FROM")?,
        ];
        let Some(smtp) = smtp else {
            return Ok(Mailer {
                transport: Transport::Disabled,
                from,
            });
        };
        let builder = match smtp.tls {
            SmtpTls::None => {
                AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(smtp.host.as_str())
            }
            SmtpTls::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&smtp.host)
                .map_err(|e| format!("SMTP TLS setup: {e}"))?,
            SmtpTls::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&smtp.host)
                .map_err(|e| format!("SMTP TLS setup: {e}"))?,
        };
        let mut builder = builder.port(smtp.port).timeout(Some(TIMEOUT));
        if let (Some(user), Some(password)) = (&smtp.user, &smtp.password) {
            builder = builder.credentials(Credentials::new(user.0.clone(), password.0.clone()));
        }
        Ok(Mailer {
            transport: Transport::Smtp(Box::new(builder.build())),
            from,
        })
    }

    /// A mailer that keeps messages in the returned inbox.
    pub fn memory() -> (Self, Arc<Mutex<Vec<Mail>>>) {
        let inbox = Arc::new(Mutex::new(Vec::new()));
        let mailer = Mailer {
            transport: Transport::Memory(inbox.clone()),
            from: [GAME_FROM, AIRACE_FROM].map(|f| f.parse().expect("a test sender")),
        };
        (mailer, inbox)
    }

    pub fn enabled(&self) -> bool {
        !matches!(self.transport, Transport::Disabled)
    }

    /// Sends from `site`'s address.
    pub async fn send(
        &self,
        site: Site,
        to: &str,
        subject: &str,
        body: &str,
    ) -> Result<(), MailError> {
        let from = &self.from[site as usize];
        match &self.transport {
            Transport::Disabled => Err(MailError::Disabled),
            Transport::Memory(inbox) => {
                lock(inbox).push(Mail {
                    from: from.to_string(),
                    to: to.into(),
                    subject: subject.into(),
                    body: body.into(),
                });
                Ok(())
            }
            Transport::Smtp(transport) => {
                // As an `Address`, not a `Mailbox`: that would take "x <to@...>" too.
                let to: Address = to.parse().map_err(|_| MailError::BadAddress)?;
                let message = Message::builder()
                    .from(from.clone())
                    .to(Mailbox::new(None, to))
                    .subject(subject)
                    .header(ContentType::TEXT_PLAIN)
                    .body(body.to_string())
                    .map_err(|_| MailError::BadAddress)?;
                transport.send(message).await.map(|_| ()).map_err(|e| {
                    // The error text can quote the address: log its kind only.
                    warn!(
                        status = e.status().map(|c| c.to_string()),
                        transient = e.is_transient(),
                        permanent = e.is_permanent(),
                        "could not send an email"
                    );
                    MailError::Failed
                })
            }
        }
    }
}
