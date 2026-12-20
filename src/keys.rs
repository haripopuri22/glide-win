//! Model keys saved by glide, in Windows Credential Manager: the user's own
//! vault, kept on this PC and read only by this Windows user, as Freefall
//! for Mac keeps them in the login Keychain. A saved key is handed only to
//! the brain, through its environment, and never written to a file or log.
//! A key set in the environment wins over a saved one.

use crate::doctor::key_names;
use crate::model::has_key_in_environment;

/// The vault entries glide owns, as `glide:OPENAI_API_KEY`.
const GLIDE_PREFIX: &str = "glide";

/// Where keys are saved: the user's Credential Manager, under a prefix.
pub struct Vault {
    prefix: String,
}

impl Vault {
    pub fn glide() -> Self {
        Self::named(GLIDE_PREFIX)
    }

    pub fn named(prefix: &str) -> Self {
        Self {
            prefix: prefix.to_string(),
        }
    }

    fn target(&self, name: &str) -> String {
        format!("{}:{name}", self.prefix)
    }

    pub fn save(&self, name: &str, key: &str) -> Result<(), String> {
        let key = key.trim();
        if key.is_empty() {
            return Err("the key is empty".into());
        }
        store::write(&self.target(name), key)
    }

    pub fn read(&self, name: &str) -> Option<String> {
        store::read(&self.target(name)).filter(|key| !key.is_empty())
    }

    /// True when there was one to forget.
    pub fn forget(&self, name: &str) -> Result<bool, String> {
        store::delete(&self.target(name))
    }
}

/// Whether a model key is there for the brain: set in the environment, or
/// saved by glide.
pub fn has_key(name: &str) -> bool {
    has_key_in_environment(name) || Vault::glide().read(name).is_some()
}

/// The saved keys the brain gets, for the names the environment leaves unset.
pub fn for_brain() -> Vec<(&'static str, String)> {
    let vault = Vault::glide();
    key_names()
        .into_iter()
        .filter(|name| !has_key_in_environment(name))
        .filter_map(|name| vault.read(name).map(|key| (name, key)))
        .collect()
}

/// A key's name glide knows, from what a user typed (`openai_api_key`).
pub fn known_name(typed: &str) -> Option<&'static str> {
    key_names()
        .into_iter()
        .find(|name| name.eq_ignore_ascii_case(typed.trim()))
}

#[cfg(windows)]
mod store {
    use windows::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
    use windows::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };
    use windows::core::{HSTRING, PWSTR};

    pub fn write(target: &str, key: &str) -> Result<(), String> {
        let target = HSTRING::from(target);
        let mut blob = key.as_bytes().to_vec();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_ptr().cast_mut()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            // This PC only: not carried to other PCs with a roaming profile.
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: the target and the blob outlive the call.
        unsafe { CredWriteW(&credential, 0) }
            .map_err(|e| format!("Windows Credential Manager refused it: {}", e.message()))
    }

    pub fn read(target: &str) -> Option<String> {
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: on success Windows allocates `found`, freed below.
        unsafe { CredReadW(&HSTRING::from(target), CRED_TYPE_GENERIC, None, &mut found) }.ok()?;
        // SAFETY: a credential Windows returned, read before it is freed.
        unsafe {
            let credential = &*found;
            let blob = std::slice::from_raw_parts(
                credential.CredentialBlob,
                credential.CredentialBlobSize as usize,
            );
            let key = String::from_utf8(blob.to_vec()).ok();
            CredFree(found.cast());
            key
        }
    }

    pub fn delete(target: &str) -> Result<bool, String> {
        // SAFETY: a plain call with a string Windows copies.
        match unsafe { CredDeleteW(&HSTRING::from(target), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(true),
            // SAFETY: the calling thread's last error, read right away.
            Err(_) if unsafe { GetLastError() } == ERROR_NOT_FOUND => Ok(false),
            Err(e) => Err(format!(
                "Windows Credential Manager refused it: {}",
                e.message()
            )),
        }
    }
}

#[cfg(not(windows))]
mod store {
    pub fn write(_: &str, _: &str) -> Result<(), String> {
        Err("keys are saved only on Windows".into())
    }

    pub fn read(_: &str) -> Option<String> {
        None
    }

    pub fn delete(_: &str) -> Result<bool, String> {
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_vault() -> Vault {
        Vault::named(&format!("glide-test-{}", std::process::id()))
    }

    #[test]
    fn a_saved_key_reads_back_and_is_forgotten() {
        let vault = test_vault();
        vault.save("OPENAI_API_KEY", " sk-test-123 \n").unwrap();
        assert_eq!(vault.read("OPENAI_API_KEY").as_deref(), Some("sk-test-123"));
        assert_eq!(vault.forget("OPENAI_API_KEY"), Ok(true));
        assert_eq!(vault.read("OPENAI_API_KEY"), None);
        assert_eq!(vault.forget("OPENAI_API_KEY"), Ok(false));
    }

    #[test]
    fn an_empty_key_is_not_saved() {
        assert!(test_vault().save("OPENAI_API_KEY", "  ").is_err());
    }

    #[test]
    fn a_key_name_is_known_whatever_its_case() {
        assert_eq!(known_name(" openai_api_key "), Some("OPENAI_API_KEY"));
        assert_eq!(known_name("PATH"), None);
    }
}
