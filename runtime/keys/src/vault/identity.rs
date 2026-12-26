//! Public OS metadata only. Nothing here opens a private key.
use super::{Failure, Result};
pub struct Principal {
    pub authority: String,
    pub subject: Vec<u8>,
    pub groups: Vec<Vec<u8>>,
}
pub struct Certificate {
    pub id: Vec<u8>,
    pub subject: String,
    pub issuer: String,
    pub start: i64,
    pub end: i64,
}

#[cfg(target_os = "linux")]
pub fn principal() -> Result<Principal> {
    // SAFETY: getgroups writes at most the supplied number of gids.
    unsafe {
        let count = libc::getgroups(0, std::ptr::null_mut());
        if !(0..=65536).contains(&count) {
            return Err(Failure::Unavailable);
        }
        let mut ids = vec![0; count as usize];
        let got = libc::getgroups(count, ids.as_mut_ptr());
        if got != count {
            return Err(Failure::Changed);
        }
        ids.push(libc::getegid());
        ids.sort_unstable();
        ids.dedup();
        Ok(Principal {
            authority: "linux.uid".into(),
            subject: libc::geteuid().to_le_bytes().to_vec(),
            groups: ids.into_iter().map(|x| x.to_le_bytes().to_vec()).collect(),
        })
    }
}
#[cfg(target_os = "linux")]
pub fn roots() -> Result<Vec<Certificate>> {
    use openssl::{
        asn1::Asn1Time,
        hash::MessageDigest,
        x509::{X509NameRef, X509},
    };
    fn name(x: &X509NameRef) -> Result<String> {
        x.entries()
            .map(|e| {
                let tag = e.object().nid().short_name().unwrap_or("OID");
                let data = e.data().to_string().map_err(|_| Failure::Invalid)?;
                Ok(format!("{tag}={data}"))
            })
            .collect::<Result<Vec<_>>>()
            .map(|v| v.join(", "))
    }
    let file =
        std::fs::read("/etc/ssl/certs/ca-certificates.crt").map_err(|_| Failure::Unavailable)?;
    let list = X509::stack_from_pem(&file).map_err(|_| Failure::Invalid)?;
    let epoch = Asn1Time::from_unix(0).map_err(|_| Failure::Unavailable)?;
    list.into_iter()
        .map(|cert| {
            let seconds = |time: &openssl::asn1::Asn1TimeRef| -> Result<i64> {
                let d = epoch.diff(time).map_err(|_| Failure::Invalid)?;
                Ok(i64::from(d.days) * 86400 + i64::from(d.secs))
            };
            Ok(Certificate {
                id: cert
                    .digest(MessageDigest::sha256())
                    .map_err(|_| Failure::Invalid)?
                    .to_vec(),
                subject: name(cert.subject_name())?,
                issuer: name(cert.issuer_name())?,
                start: seconds(cert.not_before())?,
                end: seconds(cert.not_after())?,
            })
        })
        .collect()
}

#[cfg(windows)]
pub fn principal() -> Result<Principal> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{Security::*, System::Threading::*};
    // SAFETY: the token stays open, buffers are pointer aligned and each SID
    // is copied while the token information owning it is still live.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(Failure::Denied);
        }
        let token = OwnedHandle::from_raw_handle(token);
        let query = |kind| {
            let mut len = 0;
            GetTokenInformation(
                token.as_raw_handle(),
                kind,
                std::ptr::null_mut(),
                0,
                &mut len,
            );
            if len == 0 || len > 16 * 1024 * 1024 {
                return Err(Failure::Unavailable);
            }
            let mut buf = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
            if GetTokenInformation(
                token.as_raw_handle(),
                kind,
                buf.as_mut_ptr().cast(),
                len,
                &mut len,
            ) == 0
            {
                return Err(Failure::Unavailable);
            }
            Ok(buf)
        };
        let copy = |sid: PSID| {
            std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).to_vec()
        };
        let user = query(TokenUser)?;
        let subject = copy((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid);
        let data = query(TokenGroups)?;
        let table = data.as_ptr().cast::<TOKEN_GROUPS>();
        let entries = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Groups).cast::<SID_AND_ATTRIBUTES>(),
            (*table).GroupCount as usize,
        );
        Ok(Principal {
            authority: "windows.sid".into(),
            subject,
            groups: entries.iter().map(|e| copy(e.Sid)).collect(),
        })
    }
}
#[cfg(windows)]
pub fn roots() -> Result<Vec<Certificate>> {
    use windows_sys::Win32::{
        Foundation::{GetLastError, CRYPT_E_NOT_FOUND, FILETIME},
        Security::Cryptography::*,
    };
    fn time(t: FILETIME) -> i64 {
        (((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) / 10000000) as i64 - 11644473600
    }
    fn name(blob: &CRYPT_INTEGER_BLOB) -> Result<String> {
        // SAFETY: buffers are sized in UTF-16 units, including the terminator.
        unsafe {
            let n = CertNameToStrW(
                X509_ASN_ENCODING,
                blob,
                CERT_X500_NAME_STR,
                std::ptr::null_mut(),
                0,
            );
            if n == 0 {
                return Err(Failure::Invalid);
            }
            let mut buf = vec![0; n as usize];
            if CertNameToStrW(
                X509_ASN_ENCODING,
                blob,
                CERT_X500_NAME_STR,
                buf.as_mut_ptr(),
                n,
            ) != n
            {
                return Err(Failure::Invalid);
            }
            Ok(String::from_utf16_lossy(&buf[..n as usize - 1]))
        }
    }
    struct Cursor(HCERTSTORE, *const CERT_CONTEXT);
    impl Drop for Cursor {
        fn drop(&mut self) {
            // SAFETY: only the final non-null certificate has not been consumed by enumeration.
            unsafe {
                if !self.1.is_null() {
                    CertFreeCertificateContext(self.1);
                }
                CertCloseStore(self.0, 0);
            }
        }
    }
    // SAFETY: pointers into the current certificate are copied before advancing the cursor.
    unsafe {
        let store = CertOpenSystemStoreW(0, windows_sys::w!("ROOT"));
        if store.is_null() {
            return Err(Failure::Unavailable);
        }
        let mut cursor = Cursor(store, std::ptr::null());
        let mut result = vec![];
        loop {
            cursor.1 = CertEnumCertificatesInStore(store, cursor.1);
            if cursor.1.is_null() {
                if GetLastError() != CRYPT_E_NOT_FOUND as u32 {
                    return Err(Failure::Unavailable);
                }
                break;
            }
            let cert = &*cursor.1;
            let info = &*cert.pCertInfo;
            let mut id = vec![0; 32];
            let mut n = 32;
            if CryptHashCertificate2(
                windows_sys::w!("SHA256"),
                0,
                std::ptr::null(),
                cert.pbCertEncoded,
                cert.cbCertEncoded,
                id.as_mut_ptr(),
                &mut n,
            ) == 0
                || n != 32
            {
                return Err(Failure::Unavailable);
            }
            result.push(Certificate {
                id,
                subject: name(&info.Subject)?,
                issuer: name(&info.Issuer)?,
                start: time(info.NotBefore),
                end: time(info.NotAfter),
            });
        }
        Ok(result)
    }
}
