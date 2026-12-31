//! A store in memory stands for the user's; the real one is only listed.

use super::*;

fn memory() -> Store {
    // SAFETY: the memory provider takes no parameter.
    let store = unsafe {
        crypt::CertOpenStore(
            crypt::CERT_STORE_PROV_MEMORY,
            crypt::CERT_QUERY_ENCODING_TYPE(0),
            None,
            crypt::CERT_OPEN_STORE_FLAGS(0),
            None,
        )
    };
    Store(store.unwrap())
}

fn add(store: &Store, name: &str, with_key_property: bool) {
    let mut params = rcgen::CertificateParams::new(vec!["test.invalid".to_owned()]).unwrap();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, name);
    let key = rcgen::KeyPair::generate().unwrap();
    let certificate = params.self_signed(&key).unwrap();
    let mut context = std::ptr::null_mut();
    // SAFETY: an open store, an encoded certificate and a valid out-pointer.
    unsafe {
        crypt::CertAddEncodedCertificateToStore(
            Some(store.0),
            crypt::X509_ASN_ENCODING,
            certificate.der(),
            crypt::CERT_STORE_ADD_ALWAYS,
            Some(&mut context),
        )
    }
    .unwrap();
    let context = Context(context);
    if with_key_property {
        // Names a key that does not exist: the listing must not try to open it.
        let mut container: Vec<u16> = "tinytoys-test-none\0".encode_utf16().collect();
        let info = crypt::CRYPT_KEY_PROV_INFO {
            pwszContainerName: windows::core::PWSTR(container.as_mut_ptr()),
            ..Default::default()
        };
        // SAFETY: a live context; the struct and its string live through the call, which
        // copies them.
        unsafe {
            crypt::CertSetCertificateContextProperty(
                context.as_ptr(),
                crypt::CERT_KEY_PROV_INFO_PROP_ID,
                0,
                Some((&raw const info).cast()),
            )
        }
        .unwrap();
    }
}

#[test]
fn lists_names_expiry_thumbprint_and_key() {
    let store = memory();
    add(&store, "Ada Example", true);
    add(&store, "No Key", false);
    let found = store.certificates();
    assert_eq!(found.len(), 2);
    let ada = found.iter().find(|c| c.subject == "Ada Example").unwrap();
    assert_eq!(ada.issuer, "Ada Example");
    assert!(ada.has_private_key);
    assert!(ada.not_after > SystemTime::now());
    assert!(
        !found
            .iter()
            .any(|c| c.subject == "No Key" && c.has_private_key)
    );

    let upper = ada.thumbprint.to_uppercase();
    let again = store.find(&sha1(&upper).unwrap()).unwrap();
    // SAFETY: a live context.
    assert_eq!(unsafe { describe(again.as_ptr()) }.as_ref(), Some(ada));
    assert!(store.find(&[0; 20]).is_none());
}

#[test]
fn only_a_whole_thumbprint_is_one() {
    assert!(sha1("").is_none());
    assert!(sha1(&"g".repeat(40)).is_none());
    assert!(sha1(&"é".repeat(20)).is_none());
    assert!(sha1(&"a".repeat(39)).is_none());
    assert_eq!(sha1(&"Ab".repeat(20)), Some([0xab; 20]));
    assert!(find(&"0".repeat(40)).is_none());
}

#[test]
fn the_real_store_can_be_listed() {
    // Nothing of it is printed: it names the user.
    let found = list().unwrap();
    assert!(found.iter().all(|c| c.thumbprint.len() == 40));
}
