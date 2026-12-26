//! SHA-256 and fixed-width P-256 signature verification via system providers.
use super::*;

#[cfg(windows)]
use windows_sys::Win32::Security::Cryptography::*;

#[cfg(windows)]
pub fn digest(data: &[u8]) -> Result<Digest> {
    let mut bytes = [0; 32];
    // CNG pseudo-handle, no associated provider to close.
    let size = u32::try_from(data.len())?;
    ensure!(
        unsafe {
            BCryptHash(
                BCRYPT_SHA256_ALG_HANDLE,
                std::ptr::null(),
                0,
                data.as_ptr(),
                size,
                bytes.as_mut_ptr(),
                32,
            )
        } >= 0,
        "CNG SHA-256 failed"
    );
    Ok(bytes)
}
#[cfg(target_os = "linux")]
pub fn digest(data: &[u8]) -> Result<Digest> {
    Ok(openssl::sha::sha256(data))
}

#[cfg(windows)]
pub(super) fn verify(key: &[u8; 64], signature: &[u8; 64], data: &[u8]) -> Result<()> {
    let hash = digest(data)?;
    let mut blob = [0u8; 72];
    blob[..4].copy_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob[4..8].copy_from_slice(&32u32.to_le_bytes());
    blob[8..].copy_from_slice(key);
    let mut handle = std::ptr::null_mut();
    // x,y and r,s are 32-byte big-endian integers. Only a public key is imported.
    unsafe {
        ensure!(
            BCryptImportKeyPair(
                BCRYPT_ECDSA_P256_ALG_HANDLE,
                std::ptr::null_mut(),
                BCRYPT_ECCPUBLIC_BLOB,
                &mut handle,
                blob.as_ptr(),
                72,
                0
            ) >= 0,
            "invalid publisher key"
        );
        let status = BCryptVerifySignature(
            handle,
            std::ptr::null(),
            hash.as_ptr(),
            32,
            signature.as_ptr(),
            64,
            0,
        );
        BCryptDestroyKey(handle);
        ensure!(status >= 0, "invalid release signature");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn verify(key: &[u8; 64], signature: &[u8; 64], data: &[u8]) -> Result<()> {
    use openssl::{
        bn::BigNum,
        ec::{EcGroup, EcKey},
        ecdsa::EcdsaSig,
        nid::Nid,
    };
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1)?;
    let x = BigNum::from_slice(&key[..32])?;
    let y = BigNum::from_slice(&key[32..])?;
    let public = EcKey::from_public_key_affine_coordinates(&group, &x, &y)?;
    public.check_key()?;
    let sig = EcdsaSig::from_private_components(
        BigNum::from_slice(&signature[..32])?,
        BigNum::from_slice(&signature[32..])?,
    )?;
    ensure!(
        sig.verify(&digest(data)?, &public)?,
        "invalid release signature"
    );
    Ok(())
}
