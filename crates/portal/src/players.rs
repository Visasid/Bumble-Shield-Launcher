use serde::{Deserialize, Serialize};

use crate::{CatalogError, PortalClient, ORIGIN};

#[derive(Debug, Deserialize, Serialize)]
pub struct PlayerStats {
    pub place: u64,
    pub hours: f64,
    pub deaths: u64,
    pub score: f64,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Standing {
    pub nick: String,
    #[serde(flatten)]
    pub stats: PlayerStats,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Standings {
    pub season_id: String,
    pub players: Vec<Standing>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonalStats {
    pub season_id: String,
    #[serde(flatten)]
    pub stats: PlayerStats,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Rank {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerProfile {
    pub nick: String,
    pub registered_at: String,
    pub rank: Option<Rank>,
    pub avatar_url: Option<String>,
    pub skin_preview_url: Option<String>,
    pub stats: Vec<SeasonalStats>,
    pub eternal: Option<PlayerStats>,
}

impl PortalClient {
    pub async fn standings(&self, season_id: &str) -> Result<Standings, CatalogError> {
        let path = standings_path(season_id)?;
        let standings: Standings = self.get(ORIGIN, &path).await?;
        if standings.season_id != season_id {
            return Err(CatalogError::InvalidResponse);
        }
        Ok(standings)
    }

    pub async fn player_profile(&self, nick: &str) -> Result<PlayerProfile, CatalogError> {
        let path = profile_path(nick)?;
        let profile: PlayerProfile = self.get(ORIGIN, &path).await?;
        if !profile.nick.eq_ignore_ascii_case(nick) {
            return Err(CatalogError::InvalidResponse);
        }
        Ok(profile)
    }
}

fn standings_path(season_id: &str) -> Result<String, CatalogError> {
    let uuid = season_id.len() == 36
        && season_id
            .bytes()
            .enumerate()
            .all(|(index, byte)| match index {
                8 | 13 | 18 | 23 => byte == b'-',
                _ => byte.is_ascii_hexdigit(),
            });
    if season_id != "eternal" && !uuid {
        return Err(CatalogError::InvalidInput);
    }
    Ok(format!("/api/v1/stats/{season_id}"))
}

fn profile_path(nick: &str) -> Result<String, CatalogError> {
    if !(3..=16).contains(&nick.len())
        || !nick
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err(CatalogError::InvalidInput);
    }
    Ok(format!("/api/v1/players/{nick}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_public_lookup_segments() {
        assert!(standings_path("eternal").is_ok());
        assert!(standings_path("deadbeef-0000-4000-8000-000000000000").is_ok());
        assert!(standings_path("--------0000-4000-8000-000000000000").is_err());
        assert!(standings_path("eternal?private=1").is_err());
        assert_eq!(
            profile_path("Player_1").unwrap(),
            "/api/v1/players/Player_1"
        );
        assert!(profile_path("Игрок").is_err());
        assert!(profile_path("a%2fb").is_err());
    }

    #[test]
    fn preserves_fractional_hours_negative_scores_and_tied_places() {
        let standings: Standings = serde_json::from_str(
            r#"{
          "seasonId":"eternal","players":[
            {"nick":"Alpha","hours":1.25,"deaths":4,"score":-0.75,"place":1},
            {"nick":"Beta","hours":0.25,"deaths":2,"score":-0.75,"place":1}
          ]
        }"#,
        )
        .unwrap();
        assert_eq!(standings.players[0].stats.hours, 1.25);
        assert_eq!(standings.players[0].stats.score, -0.75);
        assert_eq!(standings.players[1].stats.place, 1);
        let wire = serde_json::to_value(standings).unwrap();
        assert_eq!(wire["seasonId"], "eternal");
        assert_eq!(wire["players"][0]["score"], -0.75);

        let profile: PlayerProfile = serde_json::from_str(
            r#"{"nick":"Player","registeredAt":"2026-01-02T00:00:00Z","rank":null,"stats":[],"eternal":null}"#,
        ).unwrap();
        assert!(profile.rank.is_none() && profile.eternal.is_none());
    }
}
