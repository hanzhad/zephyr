//! `tvos-app-onboarding` — Segregated Onboarding app (`signin` and `ytkeys` flows).

pub mod error;
pub mod service;

pub use error::ServiceError;
pub use service::{
    AuthCredentialSink, AuthTokenPair, FixtureSweetTvAuthClient, FixtureYouTubeAuthClient,
    KEY_WIZARD_TTL_MS, ONBOARDING_SCHEMA_VERSION, OnboardingActionInput, OnboardingService,
    PollResult, RESULT_TTL_MS, SWEETTV_ADD_DEVICE_BASE, SWEETTV_SIGNIN_TTL_MS, SweetTvAuthClient,
    SweetTvDeviceCode, YOUTUBE_ACTIVATE_BASE, YOUTUBE_SIGNIN_TTL_MS, YouTubeApiCredentials,
    YouTubeAuthClient, YouTubeDeviceCode, guard_doc_no_secrets, is_google_api_key_valid,
    is_google_client_id_valid, is_google_client_secret_valid, onboarding_file_path,
    read_onboarding_doc, service_slug, signin_link, signin_ttl_ms, validate_youtube_key_inputs,
    write_onboarding_doc_atomic,
};
