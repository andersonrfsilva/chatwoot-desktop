use crate::{edition, http::Credentials, session::cache::scoped_directory};
use std::{borrow::Cow, fs, path::Path};

const ACCOUNT: &str = "desktop-session-v1";

pub enum Vault {
    Native,
    #[cfg(test)]
    Mock(std::sync::Mutex<Result<Option<Credentials>, ()>>),
}

enum Op {
    Read,
    Store(Credentials),
    Clear,
}

impl Vault {
    pub async fn read(&self) -> Result<Option<Credentials>, ()> {
        self.apply(Op::Read).await
    }

    pub async fn store(&self, credentials: Credentials) -> Result<(), ()> {
        self.apply(Op::Store(credentials)).await.map(drop)
    }

    pub async fn clear(&self) -> Result<(), ()> {
        self.apply(Op::Clear).await.map(drop)
    }

    async fn apply(&self, operation: Op) -> Result<Option<Credentials>, ()> {
        match self {
            Self::Native => tauri::async_runtime::spawn_blocking(move || {
                let origin = edition::origin();
                let service = service(origin, edition::fixed());
                let marker = scoped_directory(edition::data_dir().join("erase-pending"), origin);
                guarded(&marker, operation, |op| native(&service, op))
            }).await.map_err(|_| ())?,
            #[cfg(test)]
            Self::Mock(slot) => {
                let mut slot = slot.lock().unwrap();
                let value = slot.as_mut().map_err(|_| ())?;
                Ok(match operation {
                    Op::Read => value.clone(),
                    Op::Store(credentials) => { *value = Some(credentials); None }
                    Op::Clear => { *value = None; None }
                })
            }
        }
    }
}

fn service(origin: &str, fixed: bool) -> Cow<'_, str> {
    if fixed { Cow::Borrowed(origin) }
    else { Cow::Owned(format!("org.chatwootdesktop.client:{origin}")) }
}

// Record intent before touching the keyring. On restart retry deletion, never read the old slot.
fn guarded(marker: &Path, operation: Op, apply: impl FnOnce(Op) -> Result<Option<Credentials>, ()>) -> Result<Option<Credentials>, ()> {
    let operation = match operation {
        Op::Read if marker.try_exists().map_err(|_| ())? => Op::Clear,
        Op::Read => return apply(Op::Read),
        Op::Clear => {
            if fs::create_dir_all(marker).is_err() {
                // Even on a read-only filesystem, attempt to delete the credential.
                return apply(Op::Clear);
            }
            Op::Clear
        }
        store => store,
    };
    let result = apply(operation)?;
    match fs::remove_dir(marker) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(()),
        _ => Ok(result),
    }
}

fn native(service: &str, operation: Op) -> Result<Option<Credentials>, ()> {
    let entry = keyring::Entry::new(service, ACCOUNT).map_err(|_| ())?;
    match operation {
        Op::Read => match entry.get_secret() {
            Ok(bytes) => serde_json::from_slice::<Credentials>(&bytes).ok().filter(Credentials::validate).map(Some).ok_or(()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(()),
        },
        Op::Store(credentials) => {
            let bytes = serde_json::to_vec(&credentials).map_err(|_| ())?;
            entry.set_secret(&bytes).map_err(|_| ())?;
            Ok(None)
        }
        Op::Clear => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(()),
        },
    }
}

#[cfg(test)]
#[test]
fn session_vault_isolated_and_failed_erase_retried_before_restore() {
    let origin = "https://desk.invalid";
    assert_eq!(service(origin, true), origin);
    assert_ne!(service(origin, false), service(origin, true));
    assert_ne!(service(origin, false), service("https://desk.invalid:8443", false));
    let root = tempfile::tempdir().unwrap();
    let marker = scoped_directory(root.path().into(), origin);
    assert!(guarded(&marker, Op::Clear, |_| Err(())).is_err());
    assert!(guarded(&marker, Op::Read, |op| {
        assert!(matches!(op, Op::Clear));
        Err(())
    }).is_err());
    assert!(matches!(guarded(&marker, Op::Read, |op| {
        assert!(matches!(op, Op::Clear));
        Ok(None)
    }), Ok(None)));
    guarded(&marker, Op::Read, |op| {
        assert!(matches!(op, Op::Read));
        Ok(None)
    }).unwrap();
}

#[cfg(test)]
#[test]
#[ignore = "requer Keychain ou Secret Service de teste e opt-in explícito"]
fn session_vault_real() {
    assert_eq!(std::env::var("SAC_TEST_REAL_VAULT").as_deref(), Ok("1"), "configure um cofre de teste e SAC_TEST_REAL_VAULT=1");
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let slot = format!("https://desk.invalid/session-integration-{}-{nonce}", std::process::id());
    assert!(matches!(native(&slot, Op::Read), Ok(None)));
    let credentials = crate::http::Reply::test(200, serde_json::Value::Null, Some("synthetic-vault-test")).rotation.unwrap();
    let store = native(&slot, Op::Store(credentials.clone()));
    let read = native(&slot, Op::Read);
    let clear = native(&slot, Op::Clear);
    assert!(store.is_ok() && clear.is_ok());
    assert!(matches!(read, Ok(Some(found)) if found == credentials));
    assert!(matches!(native(&slot, Op::Read), Ok(None)));
}
