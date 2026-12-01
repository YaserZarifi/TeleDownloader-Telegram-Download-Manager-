use super::{friendly, to_tg_user, Telegram};
use crate::model::{AuthState, QrLogin};
use crate::store;
use anyhow::{anyhow, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use grammers_client::{client::PasswordToken, peer::User};
use grammers_session::{types::PeerInfo, updates::UpdatesLike, Session};
use grammers_tl_types as tl;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::sync::mpsc::UnboundedReceiver;

pub(super) struct Code {
    url: String,
    expires_at: i32,
}

impl Code {
    fn response(&self) -> QrLogin {
        QrLogin::Code {
            url: self.url.clone(),
            expires_at: self.expires_at,
        }
    }
}

pub(super) async fn watch_approval(
    mut updates: UnboundedReceiver<UpdatesLike>,
    flag: Arc<AtomicBool>,
) {
    use tl::enums::{Update, Updates};

    while let Some(update) = updates.recv().await {
        let is_approval = |update: &Update| matches!(update, Update::LoginToken);
        let approved = match update {
            UpdatesLike::Updates(Updates::UpdateShort(short)) => is_approval(&short.update),
            UpdatesLike::Updates(Updates::Updates(batch)) => batch.updates.iter().any(is_approval),
            UpdatesLike::Updates(Updates::Combined(batch)) => batch.updates.iter().any(is_approval),
            _ => false,
        };
        if approved {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

impl Telegram {
    pub async fn qr_login(&self) -> Result<QrLogin> {
        use tl::enums::auth::{Authorization, LoginToken as Token};
        use tl::functions::{
            account::GetPassword,
            auth::{ExportLoginToken, ImportLoginToken},
        };

        let mut inner = self.inner.lock().await;
        if inner.user.is_some() || inner.password_token.is_some() || inner.login_token.is_some() {
            let state = self.state_locked(&mut inner).await;
            return Ok(QrLogin::State { state });
        }
        inner.qr_active = true;
        // Polls stay local until Telegram signals approval or the current code expires.
        let approved = inner.qr_updated.swap(false, Ordering::Relaxed);
        if let Some(code) = inner.qr_code.as_ref().filter(|code| {
            i64::from(code.expires_at) > chrono::Utc::now().timestamp() && !approved
        }) {
            return Ok(code.response());
        }
        inner.qr_code = None;
        let creds = store::load_credentials()?.context("Telegram app credentials are missing.")?;
        let client = Self::ensure_client(&mut inner)
            .await?
            .context("Telegram app credentials are missing.")?;
        let session = Arc::clone(inner.session.as_ref().context("No connected session.")?);
        let result = match client
            .invoke(&ExportLoginToken {
                api_id: creds.api_id,
                api_hash: creds.api_hash,
                except_ids: Vec::new(),
            })
            .await
        {
            Ok(Token::MigrateTo(migration)) => {
                session.set_home_dc_id(migration.dc_id).await?;
                client
                    .invoke(&ImportLoginToken {
                        token: migration.token,
                    })
                    .await
            }
            result => result,
        };

        match result {
            Ok(Token::Token(token)) => {
                let code = Code {
                    url: format!("tg://login?token={}", URL_SAFE_NO_PAD.encode(token.token)),
                    expires_at: token.expires,
                };
                let response = code.response();
                inner.qr_code = Some(code);
                Ok(response)
            }
            Ok(Token::Success(result)) => {
                let Authorization::Authorization(auth) = result.authorization else {
                    return Err(anyhow!("Create your account in Telegram first."));
                };
                let user = User::from_raw(&client, auth.user);
                let peer = user
                    .to_ref()
                    .await
                    .map_err(|error| anyhow!("{error}"))?
                    .context("Telegram did not provide the signed-in user.")?;
                session
                    .cache_peer(&PeerInfo::User {
                        id: user.id().bare_id_unchecked(),
                        auth: Some(peer.auth),
                        bot: Some(user.is_bot()),
                        is_self: Some(true),
                    })
                    .await?;
                inner.qr_active = false;
                let user = to_tg_user(&user);
                inner.user = Some(user.clone());
                Ok(QrLogin::State {
                    state: AuthState::Ready { user },
                })
            }
            Err(error) if error.is("SESSION_PASSWORD_NEEDED") => {
                let tl::enums::account::Password::Password(password) = client
                    .invoke(&GetPassword {})
                    .await
                    .map_err(|error| anyhow!("{}", friendly(&error.to_string())))?;
                inner.password_token = Some(PasswordToken::new(password));
                let state = self.state_locked(&mut inner).await;
                Ok(QrLogin::State { state })
            }
            Err(error) => Err(anyhow!("{}", friendly(&error.to_string()))),
            Ok(Token::MigrateTo(_)) => Err(anyhow!(
                "Telegram could not connect this sign-in to the right data center."
            )),
        }
    }
}
