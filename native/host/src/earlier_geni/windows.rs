//! Use Windows Data Protection in the current user's context. The application
//! and local data folder supply extra entropy to keep this record separate.
use anyhow::{Result, ensure};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

pub(super) fn convert(bytes: &[u8], purpose: &[u8; 32], protect: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len())?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: 32,
        pbData: purpose.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    // Both immutable inputs outlive this synchronous call. On success the
    // output is a Windows allocation of exactly cbData bytes, owned by us.
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, null(), &entropy, null(), null(), flags, &mut output)
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                flags,
                &mut output,
            )
        };
        ensure!(ok != 0 && !output.pbData.is_null(), super::INVALID);
        let buffer = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = buffer.to_vec();
        buffer.fill(0);
        LocalFree(output.pbData.cast());
        Ok(copy)
    }
}
