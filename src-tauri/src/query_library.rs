use crate::{dataset::invalid, export::file_error, model::Result};
use std::{io::Write, path::Path};

#[cfg(windows)]
fn protect(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().map_err(|_| invalid("查询库过大"))?,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // DPAPI borrows input synchronously and allocates output with LocalAlloc.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(file_error(std::io::Error::last_os_error()));
        }
        let value = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(value)
    }
}

#[cfg(not(windows))]
fn protect(_: &[u8], _: bool) -> Result<Vec<u8>> {
    Err(invalid("查询库需要 Windows 用户加密"))
}

pub fn read(folder: &Path) -> Result<Option<String>> {
    match std::fs::read(folder.join("queries.dat")) {
        Ok(bytes) => Ok(Some(
            String::from_utf8(protect(&bytes, false)?).map_err(file_error)?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(file_error(e)),
    }
}

pub fn write(folder: &Path, value: &str) -> Result<()> {
    let bytes = protect(value.as_bytes(), true)?;
    let mut file = tempfile::NamedTempFile::new_in(folder).map_err(file_error)?;
    file.write_all(&bytes).map_err(file_error)?;
    file.as_file().sync_all().map_err(file_error)?;
    file.persist(folder.join("queries.dat"))
        .map_err(file_error)?;
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
fn encrypted_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    assert!(read(dir.path()).unwrap().is_none());
    let sql = "SELECT 'private draft 123'";
    write(dir.path(), sql).unwrap();
    assert_eq!(read(dir.path()).unwrap().as_deref(), Some(sql));
    let bytes = std::fs::read(dir.path().join("queries.dat")).unwrap();
    assert!(!bytes.windows(sql.len()).any(|part| part == sql.as_bytes()));
    write(dir.path(), "updated").unwrap();
    assert_eq!(read(dir.path()).unwrap().unwrap(), "updated");
}
