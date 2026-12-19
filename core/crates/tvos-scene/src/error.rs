use thiserror::Error;

/// Errors produced by `tvos-scene` runtime, layout, rendering, and preview encoding.
#[derive(Debug, Error)]
pub enum SceneError {
    #[error("QuickJS runtime error: {0}")]
    QuickJs(String),

    #[error("invalid SceneOp payload: {0}")]
    InvalidSceneOp(String),

    #[error("invalid client command from JS: {0}")]
    InvalidClientCommand(String),

    #[error("Taffy layout error: {0}")]
    Layout(String),

    #[error("EGL headless context error ({code}, egl=0x{egl_error:04x}): {message}")]
    Egl {
        code: i32,
        egl_error: u32,
        message: String,
    },

    #[error("DRM/KMS GBM display error ({code}, errno={errno}): {message}")]
    DrmKms {
        code: i32,
        errno: i32,
        message: String,
    },

    #[error("OpenGL ES / FemtoVG renderer error: {0}")]
    Renderer(String),

    #[error("libturbojpeg preview encoding error ({0})")]
    JpegEncode(i32),

    #[error("protocol codec error: {0}")]
    Protocol(#[from] tvos_protocol::ProtocolCodecError),
}
