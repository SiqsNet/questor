//! Sekrety: Windows DPAPI (powiązane z kontem Windows) albo na Linuksie AEAD z kluczem w pliku 0600.

#[cfg(windows)]
mod windows_impl {
    use std::{ptr, slice};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };

    fn transform(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
        if bytes.len() > u32::MAX as usize {
            return Err("Dane sekretu są zbyt duże.".into());
        }
        let input = CRYPT_INTEGER_BLOB {
            cbData: bytes.len() as u32,
            pbData: bytes.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: ptr::null_mut() };
        let ok = unsafe {
            if encrypt {
                CryptProtectData(&input, ptr::null(), ptr::null(), ptr::null(), ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            } else {
                CryptUnprotectData(&input, ptr::null_mut(), ptr::null(), ptr::null(),
                    ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            }
        };
        if ok == 0 {
            return Err(if encrypt {
                "Nie udało się zabezpieczyć tokenu przez Windows DPAPI."
            } else {
                "Nie można odczytać tokenu. Podaj go ponownie na tym koncie Windows."
            }.into());
        }
        let result = if output.cbData == 0 { Vec::new() } else {
            unsafe { slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() }
        };
        unsafe {
            // Wipe decrypted data before releasing the DPAPI buffer.
            if !output.pbData.is_null() {
                for i in 0..output.cbData as usize {
                    ptr::write_volatile(output.pbData.add(i), 0);
                }
                LocalFree(output.pbData.cast());
            }
        }
        Ok(result)
    }

    pub fn protect(value: &str) -> Result<Vec<u8>, String> { transform(value.as_bytes(), true) }

    pub fn unprotect(bytes: &[u8]) -> Result<String, String> {
        let raw = transform(bytes, false)?;
        String::from_utf8(raw).map_err(|_| "Zapisany token ma nieprawidłowy format.".into())
    }
}

#[cfg(windows)]
pub use windows_impl::{protect, unprotect};

/// Linux: ChaCha20-Poly1305 z losowym kluczem w pliku `secret.key` (0600) w katalogu danych.
/// Chroni przed odczytem bazy poza kontem użytkownika (kopie, eksport), ale, inaczej niż DPAPI,
/// nie przed procesami działającymi na tym samym koncie.
#[cfg(not(windows))]
mod unix_impl {
    use ring::{aead, rand::{SecureRandom, SystemRandom}};
    use std::{io::Write, os::unix::fs::{OpenOptionsExt, PermissionsExt}, path::PathBuf, sync::OnceLock};

    const MAGIC: &[u8] = b"CPTL1";
    static KEY: OnceLock<Result<[u8; 32], String>> = OnceLock::new();

    fn key_path() -> Result<PathBuf, String> {
        // Testy używają osobnego klucza w katalogu tymczasowym. Wyjątek: ręczny test na żywo (`live_ab.rs`, QUAESTOR_LIVE_AB=1)
        // czyta klucz z katalogu danych wskazanego przez XDG_DATA_HOME, czyli z KOPII danych, żeby odszyfrować jej tokeny.
        #[cfg(test)]
        {
            // Prawdziwy klucz tylko przy QUAESTOR_LIVE_AB=1 ORAZ jawnie podanym, bezwzględnym XDG_DATA_HOME (kopia danych), nigdy z domyślnego katalogu.
            let copy = std::env::var("XDG_DATA_HOME").ok().map(|v| v.trim().to_string()).filter(|v| std::path::Path::new(v).is_absolute());
            if std::env::var("QUAESTOR_LIVE_AB").as_deref() != Ok("1") || copy.is_none() { return Ok(std::env::temp_dir().join(format!("cpt-test-secret-{}.key", std::process::id()))); }
        }
        Ok(crate::platform::data_dir()?.join("secret.key"))
    }

    fn load_or_create() -> Result<[u8; 32], String> {
        let path = key_path()?;
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).map_err(|e| format!("Brak katalogu danych: {e}"))?; }
        let read = |path: &PathBuf| -> Result<[u8; 32], String> {
            let meta = std::fs::symlink_metadata(path).map_err(|_| "Nie można odczytać klucza sekretów.")?;
            if !meta.is_file() { return Err("Plik klucza sekretów jest nieprawidłowy.".into()); }
            if meta.permissions().mode() & 0o077 != 0 {
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
            }
            let bytes = std::fs::read(path).map_err(|_| "Nie można odczytać klucza sekretów.")?;
            bytes.try_into().map_err(|_| "Plik klucza sekretów ma nieprawidłowy rozmiar.".into())
        };
        if path.exists() { return read(&path); }
        let mut key = [0u8; 32];
        SystemRandom::new().fill(&mut key).map_err(|_| "Brak generatora losowego.")?;
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(mut file) => {
                file.write_all(&key).and_then(|_| file.sync_all()).map_err(|e| format!("Nie można zapisać klucza sekretów: {e}"))?;
                Ok(key)
            }
            // Inny proces (np. adapter --mcp) utworzył klucz w tym samym czasie.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => read(&path),
            Err(e) => Err(format!("Nie można zapisać klucza sekretów: {e}")),
        }
    }

    fn cipher() -> Result<aead::LessSafeKey, String> {
        let key = KEY.get_or_init(load_or_create).clone()?;
        let unbound = aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &key).map_err(|_| "Nieprawidłowy klucz sekretów.")?;
        Ok(aead::LessSafeKey::new(unbound))
    }

    pub fn protect(value: &str) -> Result<Vec<u8>, String> {
        let mut nonce = [0u8; aead::NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).map_err(|_| "Brak generatora losowego.")?;
        let mut data = value.as_bytes().to_vec();
        cipher()?.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::from(MAGIC), &mut data)
            .map_err(|_| "Nie udało się zabezpieczyć tokenu.")?;
        Ok([MAGIC, &nonce, &data].concat())
    }

    pub fn unprotect(bytes: &[u8]) -> Result<String, String> {
        let invalid = "Nie można odczytać tokenu. Podaj go ponownie na tym koncie.";
        let rest = bytes.strip_prefix(MAGIC).filter(|r| r.len() >= aead::NONCE_LEN + aead::MAX_TAG_LEN).ok_or(invalid)?;
        let (nonce, sealed) = rest.split_at(aead::NONCE_LEN);
        let nonce = aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| invalid)?;
        let mut data = sealed.to_vec();
        let plain = cipher()?.open_in_place(nonce, aead::Aad::from(MAGIC), &mut data).map_err(|_| invalid)?;
        String::from_utf8(plain.to_vec()).map_err(|_| "Zapisany token ma nieprawidłowy format.".into())
    }
}

#[cfg(not(windows))]
pub use unix_impl::{protect, unprotect};

#[cfg(test)]
mod tests {
    #[test]
    fn current_user_roundtrip_and_invalid_blob() {
        let plain = "synthetic-test-value-zażółć";
        let encrypted = super::protect(plain).unwrap();
        assert_ne!(encrypted, plain.as_bytes());
        assert_eq!(super::unprotect(&encrypted).unwrap(), plain);
        assert!(super::unprotect(b"not-a-dpapi-blob").is_err());
    }
}
