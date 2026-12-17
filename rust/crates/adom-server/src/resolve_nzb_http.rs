use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::header::CONTENT_TYPE;
use axum::http::{Response, StatusCode};
use axum::response::IntoResponse;

use adom_debrid::torbox_usenet::NzbPlayOutcome;
use adom_debrid::DebridError;

/// Uma linha por play: sem ela não dava para saber se o clique criou o
/// download. Só o prefixo do guid e o tipo — nunca chave, URL ou mensagem do
/// upstream (que pode carregar a chave).
pub(super) fn log_outcome(
    guid: &str,
    service: &str,
    remembered: bool,
    outcome: &Result<NzbPlayOutcome, DebridError>,
) {
    eprintln!(
        "[nzb] play {} {service} {}{}",
        &guid[..guid.len().min(8)],
        outcome_label(outcome),
        if remembered {
            " (download lembrado)"
        } else {
            ""
        }
    );
}

pub(super) fn outcome_label(outcome: &Result<NzbPlayOutcome, DebridError>) -> &'static str {
    match outcome {
        Ok(NzbPlayOutcome::Ready { .. }) => "pronto",
        Ok(NzbPlayOutcome::Pending { .. }) => "baixando",
        Ok(NzbPlayOutcome::NeedNzb) => "sem-download",
        Err(DebridError::Quota(_)) => "erro=quota",
        Err(DebridError::Auth(_)) => "erro=auth",
        Err(DebridError::RateLimit { .. }) => "erro=rate-limit",
        Err(DebridError::NoVideo(_) | DebridError::EpisodePick { .. }) => "erro=sem-video",
        Err(_) => "erro",
    }
}

pub(super) fn debrid_error_response(err: DebridError) -> Response<Body> {
    let status = match &err {
        DebridError::Quota(_) => StatusCode::PAYMENT_REQUIRED,
        DebridError::Auth(_) => StatusCode::FORBIDDEN,
        DebridError::RateLimit { .. } => StatusCode::TOO_MANY_REQUESTS,
        DebridError::NoVideo(_) | DebridError::EpisodePick { .. } => StatusCode::NOT_FOUND,
        _ => StatusCode::BAD_GATEWAY,
    };
    text_res(status, err.message())
}

pub(super) fn text_res(status: StatusCode, body: &str) -> Response<Body> {
    (
        status,
        [(CONTENT_TYPE, "text/plain; charset=utf-8")],
        body.to_string(),
    )
        .into_response()
}

pub(super) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
