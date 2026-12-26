//! Regression tests for PR #127 host-allowlist URL parsing (`extract_url_host`).

use asset_pipeline::SharedAssetPipeline;
use blob_cache::MemBlobCache;
use contracts::common::{AssetId, AssetVariant};
use contracts::data::{AssetControlPort, AssetPrefetchReq, DataError};
use imgdec::{DecodedImage, ImageDecodeError, ImageDecoderPort};

#[derive(Clone)]
struct NoopDecoder;

impl ImageDecoderPort for NoopDecoder {
    fn decode_rgba8(
        &self,
        _bytes: &[u8],
        _max_width: u32,
        _max_height: u32,
    ) -> Result<DecodedImage, ImageDecodeError> {
        Err(ImageDecodeError::EmptyInput)
    }
}

fn make_pipeline(allowed_hosts: Vec<&str>) -> SharedAssetPipeline<MemBlobCache, NoopDecoder> {
    SharedAssetPipeline::new(
        MemBlobCache::new(16 * 1024),
        NoopDecoder,
        16 * 1024,
        64,
        64,
        allowed_hosts.into_iter().map(String::from).collect(),
        None,
    )
}

fn req(url: &str) -> AssetPrefetchReq {
    AssetPrefetchReq {
        id: AssetId("asset-1".to_string()),
        variant: AssetVariant::Poster,
        url: url.to_string(),
    }
}

#[test]
fn prefetch_blocks_userinfo_with_password_bypass() {
    let pipeline = make_pipeline(vec!["allowed.com"]);
    let err = pipeline
        .prefetch_assets(&[req("https://allowed.com:pw@evil.com/a.png")])
        .expect_err("userinfo with password must not bypass allowlist");
    assert_eq!(
        err,
        DataError::AllowlistBlocked {
            host: "evil.com".to_string()
        }
    );
}

#[test]
fn prefetch_blocks_userinfo_without_password_bypass() {
    let pipeline = make_pipeline(vec!["allowed.com"]);
    let err = pipeline
        .prefetch_assets(&[req("https://allowed.com@evil.com/a.png")])
        .expect_err("userinfo without password must not bypass allowlist");
    assert_eq!(
        err,
        DataError::AllowlistBlocked {
            host: "evil.com".to_string()
        }
    );
}

#[test]
fn prefetch_blocks_multiple_at_signs_bypass() {
    let pipeline = make_pipeline(vec!["allowed.com"]);
    let err = pipeline
        .prefetch_assets(&[req("https://allowed.com@other.com@evil.com/a.png")])
        .expect_err("multiple @ signs must parse host after last @");
    assert_eq!(
        err,
        DataError::AllowlistBlocked {
            host: "evil.com".to_string()
        }
    );
}

#[test]
fn prefetch_allows_exact_host_and_subdomain_with_optional_port() {
    let pipeline = make_pipeline(vec!["allowed.com"]);
    assert_eq!(
        pipeline.prefetch_assets(&[
            req("https://allowed.com/a.png"),
            req("https://allowed.com:443/b.png"),
            req("https://cdn.allowed.com:8443/c.png"),
        ]),
        Ok(())
    );
}

#[test]
fn prefetch_parses_bracketed_ipv6_literals_and_optional_port() {
    let domain_only = make_pipeline(vec!["allowed.com"]);
    assert_eq!(
        domain_only.prefetch_assets(&[req("https://[::1]:8080/a.png")]),
        Err(DataError::AllowlistBlocked {
            host: "::1".to_string()
        })
    );
    assert_eq!(
        domain_only.prefetch_assets(&[req("https://[::1]/a.png")]),
        Err(DataError::AllowlistBlocked {
            host: "::1".to_string()
        })
    );

    let ipv6_allowed = make_pipeline(vec!["::1"]);
    assert_eq!(
        ipv6_allowed.prefetch_assets(&[
            req("https://[::1]:8080/a.png"),
            req("https://[::1]/a.png"),
            req("https://user:pw@[::1]:8080/a.png"),
        ]),
        Ok(())
    );
}

#[test]
fn prefetch_blocks_malformed_ports_and_brackets() {
    let pipeline = make_pipeline(vec!["allowed.com"]);
    for bad in [
        "https://allowed.com:notaport/a.png",
        "https://allowed.com:/a.png",
        "https://allowed.com:80:90/a.png",
        "https://[::1/a.png",
        "https://[]/a.png",
        "https://[::1]junk/a.png",
        "https://[::1]:abc/a.png",
    ] {
        let res = pipeline.prefetch_assets(&[req(bad)]);
        assert!(
            matches!(res, Err(DataError::AllowlistBlocked { .. })),
            "expected AllowlistBlocked for {bad}, got {res:?}"
        );
    }
}

#[test]
fn prefetch_blocks_backslash_whitespace_and_control_chars() {
    let pipeline = make_pipeline(vec!["allowed.com"]);
    for bad in [
        "https://evil.com\\@allowed.com/a.png",
        "https://allowed.com\\path/a.png",
        "https://evil.com\\foo@allowed.com/a.png",
        "https://allowed.com /a.png",
        "https:// allowed.com/a.png",
        "https://evil.com\t@allowed.com/a.png",
        "https://allowed.com/a b.png",
        "https://allowed.com/\na.png",
        "https://allowed.com/\ra.png",
        "https://allowed.com\u{0000}/a.png",
        "https://allowed.com\u{001f}/a.png",
        "https://allowed.com\u{007f}/a.png",
        "https://evil.com\u{0001}@allowed.com/a.png",
    ] {
        let res = pipeline.prefetch_assets(&[req(bad)]);
        assert!(
            matches!(res, Err(DataError::AllowlistBlocked { .. })),
            "expected AllowlistBlocked for {bad:?}, got {res:?}"
        );
    }
}