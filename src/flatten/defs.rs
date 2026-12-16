//! Table definitions (`Def`, `DEFS`) and the column kinds shared by the flattening code.

pub struct Def {
    pub name: &'static str,
    /// Columns that come from the collection itself, not from the JSON object: written first.
    pub(super) extras: &'static [(&'static str, Kind)],
    /// Top-level fields of the object that live in their own table.
    pub(super) skip: &'static [&'static str],
    /// Dictionary encoding: good for values that repeat (events, damage), bad for ever-growing numbers
    /// (frames, participants), which delta encoding packs far better.
    pub(super) dictionary: bool,
    /// Columns a view has even before the first lot, so that SQL reading the table works on an empty lab.
    pub seed: &'static str,
    /// Order of the rows of a compacted file (`pinkward compact`), empty to keep the order they were collected in.
    /// Rows clustered on the column every model filters on let the zone maps of each row group skip the others:
    /// a model of the elite monsters reads 1 % of the events instead of all of them.
    pub cluster: &'static str,
}

pub(super) const DAMAGE_DIRECTIONS: [&str; 4] = [
    "victimDamageDealt",
    "victimDamageReceived",
    "victimTeamfightDamageDealt",
    "victimTeamfightDamageReceived",
];

const MATCH_KEY: &[(&str, Kind)] = &[("match_id", Kind::Str), ("collected_at", Kind::Ts)];
const FRAME_KEY: &[(&str, Kind)] = &[
    ("match_id", Kind::Str),
    ("collected_at", Kind::Ts),
    ("minute", Kind::Int32),
];
const EVENT_KEY: &[(&str, Kind)] = &[
    ("match_id", Kind::Str),
    ("collected_at", Kind::Ts),
    ("minute", Kind::Int32),
    ("event_index", Kind::Int32),
];
const DAMAGE_KEY: &[(&str, Kind)] = &[
    ("match_id", Kind::Str),
    ("collected_at", Kind::Ts),
    ("minute", Kind::Int32),
    ("event_index", Kind::Int32),
    ("direction", Kind::Str),
];
const ITEM_KEY: &[(&str, Kind)] = &[
    ("item_id", Kind::Str),
    ("collected_at", Kind::Ts),
    ("version", Kind::Str),
];
const PUUID_KEY: &[(&str, Kind)] = &[("puuid", Kind::Str), ("collected_at", Kind::Ts)];

pub(super) const MATCHES: usize = 0;
pub(super) const PARTICIPANTS: usize = 1;
pub(super) const TEAMS: usize = 2;
pub(super) const FRAMES: usize = 3;
pub(super) const EVENTS: usize = 4;
pub(super) const KILL_DAMAGE: usize = 5;
pub(super) const LEAGUE: usize = 6;
pub(super) const ACCOUNTS: usize = 7;
pub(super) const ITEMS: usize = 8;

pub const DEFS: &[Def] = &[
    Def {
        name: "riot_matches",
        dictionary: false,
        extras: MATCH_KEY,
        skip: &["participants", "teams"],
        seed: "match_id VARCHAR, collected_at TIMESTAMP, gameStartTimestamp BIGINT, gameDuration BIGINT, gameVersion VARCHAR, queueId BIGINT",
        cluster: "",
    },
    Def {
        name: "riot_participants",
        dictionary: false,
        extras: MATCH_KEY,
        skip: &[],
        seed: "match_id VARCHAR, collected_at TIMESTAMP, participantId BIGINT, puuid VARCHAR, riotIdGameName VARCHAR, riotIdTagline VARCHAR, teamId BIGINT, teamPosition VARCHAR, championId BIGINT, championName VARCHAR, win BOOLEAN, kills BIGINT, deaths BIGINT, assists BIGINT, totalMinionsKilled BIGINT, neutralMinionsKilled BIGINT, goldEarned BIGINT, goldSpent BIGINT, totalDamageDealtToChampions BIGINT, totalDamageTaken BIGINT, damageDealtToTurrets BIGINT, damageDealtToBuildings BIGINT, totalTimeSpentDead BIGINT, totalAllyJungleMinionsKilled BIGINT, totalEnemyJungleMinionsKilled BIGINT, doubleKills BIGINT, tripleKills BIGINT, quadraKills BIGINT, pentaKills BIGINT, gameEndedInSurrender BOOLEAN, gameEndedInEarlySurrender BOOLEAN, teamEarlySurrendered BOOLEAN, visionScore BIGINT",
        cluster: "",
    },
    Def {
        name: "riot_teams",
        dictionary: false,
        extras: MATCH_KEY,
        skip: &[],
        seed: "match_id VARCHAR, collected_at TIMESTAMP, teamId BIGINT, win BOOLEAN",
        cluster: "",
    },
    Def {
        name: "riot_frames",
        dictionary: false,
        extras: FRAME_KEY,
        skip: &[],
        seed: "match_id VARCHAR, collected_at TIMESTAMP, minute INTEGER, participantId BIGINT, totalGold BIGINT, xp BIGINT, level BIGINT, minionsKilled BIGINT, jungleMinionsKilled BIGINT, damageStats_totalDamageDoneToChampions BIGINT",
        cluster: "",
    },
    Def {
        name: "riot_events",
        dictionary: true,
        extras: EVENT_KEY,
        skip: &DAMAGE_DIRECTIONS,
        seed: "match_id VARCHAR, collected_at TIMESTAMP, minute INTEGER, event_index INTEGER, \"type\" VARCHAR, \"timestamp\" BIGINT, participantId BIGINT, killerId BIGINT, victimId BIGINT, creatorId BIGINT, teamId BIGINT, killerTeamId BIGINT, assistingParticipantIds BIGINT[], position_x BIGINT, position_y BIGINT, bounty BIGINT, shutdownBounty BIGINT, buildingType VARCHAR, towerType VARCHAR, laneType VARCHAR, monsterType VARCHAR, monsterSubType VARCHAR, wardType VARCHAR, itemId BIGINT, skillSlot BIGINT, \"level\" BIGINT, levelUpType VARCHAR, killType VARCHAR, multiKillLength BIGINT, beforeId BIGINT, afterId BIGINT, goldGain BIGINT",
        cluster: "\"type\", match_id, \"timestamp\", event_index",
    },
    Def {
        name: "riot_kill_damage",
        dictionary: true,
        extras: DAMAGE_KEY,
        skip: &[],
        seed: "match_id VARCHAR, collected_at TIMESTAMP, minute INTEGER, event_index INTEGER, direction VARCHAR, basic BOOLEAN, magicDamage BIGINT, name VARCHAR, participantId BIGINT, physicalDamage BIGINT, spellName VARCHAR, spellSlot BIGINT, trueDamage BIGINT, \"type\" VARCHAR",
        cluster: "direction, match_id, minute, event_index",
    },
    Def {
        name: "riot_league",
        dictionary: true,
        extras: PUUID_KEY,
        skip: &[],
        seed: "puuid VARCHAR, collected_at TIMESTAMP, queueType VARCHAR, tier VARCHAR, \"rank\" VARCHAR, leaguePoints BIGINT, wins BIGINT, losses BIGINT",
        cluster: "",
    },
    Def {
        name: "riot_accounts",
        dictionary: true,
        extras: PUUID_KEY,
        skip: &[],
        seed: "puuid VARCHAR, collected_at TIMESTAMP, gameName VARCHAR, tagLine VARCHAR",
        cluster: "",
    },
    // Data Dragon `item.json` (static game data, one lot per game version): not a Riot API document of a match
    Def {
        name: "riot_items",
        dictionary: true,
        extras: ITEM_KEY,
        skip: &["description", "colloq", "image"],
        seed: "item_id VARCHAR, collected_at TIMESTAMP, version VARCHAR, name VARCHAR, gold_base BIGINT, gold_total BIGINT, gold_sell BIGINT, gold_purchasable BOOLEAN, \"into\" VARCHAR[], \"from\" VARCHAR[], tags VARCHAR[], depth BIGINT, consumed BOOLEAN, maps_11 BOOLEAN",
        cluster: "",
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Null,
    Int,
    Float,
    Bool,
    Str,
    ListInt,
    ListFloat,
    ListBool,
    ListStr,
    ListEmpty,
    Int32,
    Ts,
}

/// Type of a column that holds values of both kinds. Anything irreconcilable becomes text.
pub(super) fn join(a: Kind, b: Kind) -> Kind {
    use Kind::*;
    match (a, b) {
        (x, y) if x == y => x,
        (Null, x) | (x, Null) => x,
        (Int, Float) | (Float, Int) => Float,
        (ListEmpty, x @ (ListInt | ListFloat | ListBool | ListStr))
        | (x @ (ListInt | ListFloat | ListBool | ListStr), ListEmpty) => x,
        (ListInt, ListFloat) | (ListFloat, ListInt) => ListFloat,
        _ => Str,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_indices_match_defs() {
        let expected = [
            (MATCHES, "riot_matches"),
            (PARTICIPANTS, "riot_participants"),
            (TEAMS, "riot_teams"),
            (FRAMES, "riot_frames"),
            (EVENTS, "riot_events"),
            (KILL_DAMAGE, "riot_kill_damage"),
            (LEAGUE, "riot_league"),
            (ACCOUNTS, "riot_accounts"),
            (ITEMS, "riot_items"),
        ];
        assert_eq!(DEFS.len(), expected.len());
        for (i, name) in expected {
            assert_eq!(DEFS[i].name, name);
        }
    }
}
