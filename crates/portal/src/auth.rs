use serde::{Deserialize, Serialize};

use crate::players::Rank;
use crate::{http_builder, PortalClient, ORIGIN};
use reqwest::{Client, Response, StatusCode, Url};

pub const CLIENT_ID: &str = "bumble-shield-launcher";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountProfile {
    pub id: String,
    pub nick: String,
    pub rank: Option<Rank>,
    pub avatar_url: Option<String>,
}

#[derive(Deserialize)]
pub struct TokenPair {
    token_type: String,
    scope: String,
    pub access_token: String,
    pub expires_in: u64,
    pub refresh_token: String,
    refresh_expires_in: u64,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthError {
    Expired,
    Network,
    Unavailable,
    Protocol,
}

pub struct AuthApi {
    http: Client,
}

impl AuthApi {
    pub fn new() -> Result<Self, reqwest::Error> {
        let http = http_builder().retry(reqwest::retry::never()).build()?;
        Ok(Self { http })
    }

    pub async fn exchange(
        &self,
        callback: &str,
        code: &str,
        verifier: &str,
    ) -> Result<TokenPair, AuthError> {
        self.token(&[
            ("grant_type", "authorization_code"),
            ("redirect_uri", callback),
            ("code", code),
            ("code_verifier", verifier),
        ])
        .await
    }

    pub async fn refresh(&self, refresh_token: &str) -> Result<TokenPair, AuthError> {
        self.token(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ])
        .await
    }

    async fn token(&self, fields: &[(&str, &str)]) -> Result<TokenPair, AuthError> {
        self.token_at(ORIGIN, fields).await
    }

    async fn token_at(
        &self,
        origin: &str,
        fields: &[(&str, &str)],
    ) -> Result<TokenPair, AuthError> {
        let mut form = vec![("client_id", CLIENT_ID)];
        form.extend_from_slice(fields);
        let response = self
            .http
            .post(format!("{origin}/api/v1/auth/token"))
            .form(&form)
            .send()
            .await
            .map_err(|_| AuthError::Network)?;
        if response.status() == StatusCode::BAD_REQUEST {
            #[derive(Deserialize)]
            struct Rejection {
                error: String,
            }
            return match PortalClient::decode::<Rejection>(response).await {
                Ok(reply) if reply.error == "invalid_grant" => Err(AuthError::Expired),
                _ => Err(AuthError::Protocol),
            };
        }
        let pair: TokenPair = json(response).await?;
        if !pair.token_type.eq_ignore_ascii_case("Bearer")
            || pair.scope != "profile"
            || !(1..=900).contains(&pair.expires_in)
            || !(1..=2_592_000).contains(&pair.refresh_expires_in)
            || !valid_token(&pair.access_token)
            || !valid_token(&pair.refresh_token)
        {
            return Err(AuthError::Protocol);
        }
        Ok(pair)
    }

    pub async fn me(&self, access_token: &str) -> Result<AccountProfile, AuthError> {
        let response = self
            .http
            .get(format!("{ORIGIN}/api/v1/me"))
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|_| AuthError::Network)?;
        json(response).await
    }

    pub async fn revoke(&self, token: &str) -> Result<(), AuthError> {
        let response = self
            .http
            .post(format!("{ORIGIN}/api/v1/auth/revoke"))
            .form(&[("client_id", CLIENT_ID), ("token", token)])
            .send()
            .await
            .map_err(|_| AuthError::Network)?;
        check_status(response.status())
    }
}

pub fn authorization_url(callback: &str, state: &str, challenge: &str) -> Url {
    let mut url =
        Url::parse(&format!("{ORIGIN}/api/v1/auth/authorize")).expect("fixed HTTPS origin");
    url.query_pairs_mut()
        .append_pair("client_id", CLIENT_ID)
        .append_pair("redirect_uri", callback)
        .append_pair("response_type", "code")
        .append_pair("state", state)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256");
    url
}

fn check_status(status: StatusCode) -> Result<(), AuthError> {
    match status {
        StatusCode::OK => Ok(()),
        StatusCode::UNAUTHORIZED => Err(AuthError::Expired),
        status if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS => {
            Err(AuthError::Unavailable)
        }
        _ => Err(AuthError::Protocol),
    }
}

async fn json<T: serde::de::DeserializeOwned>(response: Response) -> Result<T, AuthError> {
    check_status(response.status())?;
    PortalClient::decode(response)
        .await
        .map_err(|cause| match cause {
            crate::CatalogError::Network => AuthError::Network,
            _ => AuthError::Protocol,
        })
}

fn valid_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'~'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[test]
    fn authorization_only_targets_the_portal_and_preserves_redirect_uri() {
        let callback = "http://127.0.0.1:49152/auth/callback";
        let url = authorization_url(callback, "fictional_state", "fictional_challenge");
        assert_eq!(url.host_str(), Some("bumbles.mooo.com"));
        assert_eq!(url.path(), "/api/v1/auth/authorize");
        let fields: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(fields["redirect_uri"], callback);
        assert_eq!(fields["code_challenge_method"], "S256");
    }

    #[tokio::test]
    async fn refresh_posts_a_form_and_distinguishes_expiry_from_outage() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for (status, body) in [
                (
                    "200 OK",
                    r#"{"token_type":"Bearer","scope":"profile","access_token":"test_access","refresh_token":"test_rotated","expires_in":900,"refresh_expires_in":2500000}"#,
                ),
                ("400 Bad Request", r#"{"error":"invalid_grant"}"#),
                (
                    "503 Service Unavailable",
                    r#"{"error":"temporarily_unavailable"}"#,
                ),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let ending = b"client_id=bumble-shield-launcher&grant_type=refresh_token&refresh_token=fictional_token";
                while !request.ends_with(ending) {
                    let mut buffer = [0; 1024];
                    let n = socket.read(&mut buffer).await.unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&buffer[..n]);
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                assert!(request.starts_with("post /api/v1/auth/token "));
                assert!(request.contains("content-type: application/x-www-form-urlencoded"));
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let api = AuthApi::new().unwrap();
        let refresh = || {
            api.token_at(
                &origin,
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", "fictional_token"),
                ],
            )
        };
        let pair = refresh().await.unwrap();
        assert_eq!(pair.refresh_token, "test_rotated");
        assert_eq!(refresh().await.err(), Some(AuthError::Expired));
        assert_eq!(refresh().await.err(), Some(AuthError::Unavailable));
        server.await.unwrap();
    }
}
