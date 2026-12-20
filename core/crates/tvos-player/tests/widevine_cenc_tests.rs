use std::path::Path;
use std::sync::Mutex;

use tvos_player::drm::{CencSubsample, WvDecrypter, WvError};
use tvos_player::widevine::{
    CencSample, DlopenWidevineCdm, FakeWidevineCdm, LicenseHttpClient, WidevineCdm, WidevineError,
    acquire_license,
};

struct FakeLicenseServer {
    calls: Mutex<Vec<(String, Vec<u8>)>>,
    response: Result<Vec<u8>, WidevineError>,
}

impl FakeLicenseServer {
    fn ok(license: Vec<u8>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            response: Ok(license),
        }
    }

    fn failing(msg: &str) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            response: Err(WidevineError::LicenseTransport(msg.to_owned())),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl LicenseHttpClient for FakeLicenseServer {
    fn post_license(
        &self,
        license_url: &str,
        challenge: &[u8],
        _headers: &[(String, String)],
    ) -> Result<Vec<u8>, WidevineError> {
        self.calls
            .lock()
            .unwrap()
            .push((license_url.to_owned(), challenge.to_vec()));
        self.response.clone()
    }
}

#[test]
fn fake_cdm_full_lifecycle_license_exchange_and_cenc_subsample_decrypt() {
    let mut cdm = FakeWidevineCdm::new();
    let content_key = [0x5Au8; 16];
    let key_id = [0x11u8; 16];
    let iv = [0x22u8; 16];
    let pssh = b"\x00\x00\x00\x20pssh-widevine-init-data";

    let server = FakeLicenseServer::ok(content_key.to_vec());
    let session_id = acquire_license(
        &mut cdm,
        &server,
        "https://license.example.invalid/wv",
        pssh,
        &[("x-drm-token".to_owned(), "test-tok".to_owned())],
    )
    .expect("license acquisition should succeed");

    assert_eq!(server.call_count(), 1);
    assert_eq!(cdm.active_session_count(), 1);

    // Build a CENC sample with two subsamples: (clear=4, cipher=6) and (clear=2, cipher=4).
    let plaintext = b"HDR1SECRET__M2DATA".to_vec();
    assert_eq!(plaintext.len(), 18);
    let subsamples = [
        CencSubsample {
            clear_bytes: 4,
            cipher_bytes: 8,
        },
        CencSubsample {
            clear_bytes: 2,
            cipher_bytes: 4,
        },
    ];
    let ciphertext = FakeWidevineCdm::encrypt_cenc_for_test(&content_key, &iv, &plaintext, &subsamples)
        .expect("encrypt test sample");

    // Clear ranges remain untouched; cipher ranges differ from plaintext.
    assert_eq!(&ciphertext[0..4], b"HDR1");
    assert_ne!(&ciphertext[4..12], b"SECRET__");
    assert_eq!(&ciphertext[12..14], b"M2");
    assert_ne!(&ciphertext[14..18], b"DATA");

    let sample = CencSample {
        key_id: &key_id,
        iv: &iv,
        data: &ciphertext,
        subsamples: &subsamples,
    };
    let decrypted = cdm
        .decrypt_cenc(&session_id, &sample)
        .expect("CENC subsample decrypt should succeed");
    assert_eq!(decrypted, plaintext);

    // Clean teardown closes session and blocks further decrypt.
    cdm.close_session(&session_id).expect("close session");
    assert_eq!(cdm.active_session_count(), 0);
    assert_eq!(cdm.closed_session_count(), 1);

    let after_close = cdm.decrypt_cenc(&session_id, &sample);
    assert!(matches!(after_close, Err(WidevineError::SessionClosed(_))));
}

#[test]
fn fake_cdm_enforces_pssh_license_and_subsample_validation() {
    let mut cdm = FakeWidevineCdm::new();
    let sid = cdm.create_session().expect("create session");

    // Empty PSSH is rejected.
    let err = cdm.generate_challenge(&sid, &[]).unwrap_err();
    assert!(matches!(err, WidevineError::InvalidPssh(_)));

    // Decrypt before license update fails with LicenseRequired.
    let key_id = [0x11u8; 16];
    let iv = [0x22u8; 16];
    let sample = CencSample {
        key_id: &key_id,
        iv: &iv,
        data: b"0123456789abcdef",
        subsamples: &[],
    };
    let err = cdm.decrypt_cenc(&sid, &sample).unwrap_err();
    assert!(matches!(err, WidevineError::LicenseRequired(_)));

    // All-zero key license is rejected.
    let err = cdm.update_license(&sid, &[0u8; 16]).unwrap_err();
    assert!(matches!(err, WidevineError::InvalidLicense(_)));

    // Valid license allows decrypt, but mismatched subsample sum is rejected.
    cdm.update_license(&sid, &[0xABu8; 16]).expect("valid license");
    let bad_subs = [CencSubsample {
        clear_bytes: 5,
        cipher_bytes: 5,
    }];
    let bad_sample = CencSample {
        key_id: &key_id,
        iv: &iv,
        data: b"0123456789abcdef",
        subsamples: &bad_subs,
    };
    let err = cdm.decrypt_cenc(&sid, &bad_sample).unwrap_err();
    assert!(matches!(err, WidevineError::InvalidSubsample(_)));
}

#[test]
fn acquire_license_cleans_up_session_when_http_transport_fails() {
    let mut cdm = FakeWidevineCdm::new();
    let server = FakeLicenseServer::failing("503 service unavailable");
    let err = acquire_license(
        &mut cdm,
        &server,
        "https://license.example.invalid/wv",
        b"pssh-bytes",
        &[],
    )
    .unwrap_err();

    assert!(matches!(err, WidevineError::LicenseTransport(_)));
    assert_eq!(cdm.active_session_count(), 0);
    assert_eq!(cdm.closed_session_count(), 1);
}

#[test]
fn dlopen_cdm_reports_missing_library_and_c_shim_enforces_subsample_bounds() {
    let err = DlopenWidevineCdm::open(Path::new("/nonexistent/libwidevinecdm.so")).unwrap_err();
    assert!(matches!(err, WidevineError::CdmLoad(_)));

    // Test-mode C shim supports CENC subsample decrypt and validates subsample length sums.
    let mut dec = WvDecrypter::new_test_decryptor().expect("open test decrypter");
    let key = [0x33u8; 16];
    let iv = [0x44u8; 16];
    dec.set_key_iv(&key, &iv).expect("set key/iv");

    let plain = b"CLEAR_ENCRYPTED!".to_vec();
    let subs = [CencSubsample {
        clear_bytes: 6,
        cipher_bytes: 10,
    }];
    let cipher = dec
        .decrypt_cenc(&[0x01u8; 16], &iv, &plain, &subs)
        .expect("encrypt via XOR CENC shim");
    assert_eq!(&cipher[0..6], b"CLEAR_");
    assert_ne!(&cipher[6..16], b"ENCRYPTED!");

    let roundtrip = dec
        .decrypt_cenc(&[0x01u8; 16], &iv, &cipher, &subs)
        .expect("decrypt via XOR CENC shim");
    assert_eq!(roundtrip, plain);

    let bad_subs = [CencSubsample {
        clear_bytes: 2,
        cipher_bytes: 2,
    }];
    let err = dec
        .decrypt_cenc(&[0x01u8; 16], &iv, &cipher, &bad_subs)
        .unwrap_err();
    assert!(matches!(err, WvError::InvalidSubsample(_)));
}
