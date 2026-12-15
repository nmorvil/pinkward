//! Integer keys. Riot names a player by a 78-character `puuid` and a match by a string (`EUW1_7612345678`); every
//! join, group, window and sort of the models compares those on millions of rows. The models work on integers
//! derived from them instead, with no table to keep in step:
//!
//! - `match_key = pw_match_key(match_id)`: the platform (up to 4 characters of `0-9A-Z`, base 44) in the high bits,
//!   the number of the match in the low 41. Reversible (`pw_match_id(match_key)`), ordered like the number within
//!   a platform, and the same in every pass and every lab. An id of any other shape stops the pass with an error
//!   instead of colliding with another one.
//! - `player_id = pw_player_id(puuid)`: the low 63 bits of the MD5 of the puuid. The same in every pass and every
//!   lab, whatever order the players come in (two of a million players share one with a probability of 1 in 10^7).
//!
//! The flat tables keep the Riot strings; the staging models add the integers (`stg_matches`, `stg_participants`)
//! and the models downstream read only those. The engine needs to know where a derived key comes from to find the
//! keys of new lots (`-- unique_key: match_key`): see `DERIVED`.

/// SQL macros, created in every database (`Db::open`): stored in it, so that every connection, the API's included,
/// has them.
pub const MACROS: &str = "
CREATE OR REPLACE MACRO pw_match_key(m) AS CASE
    WHEN m IS NULL THEN NULL
    WHEN regexp_full_match(m, '[0-9A-Z]{1,4}_[1-9][0-9]{0,11}') THEN
        (  (ascii(split_part(m, '_', 1)[1]) - 47)
         + coalesce(nullif(ascii(split_part(m, '_', 1)[2]), 0) - 47, 0) * 44
         + coalesce(nullif(ascii(split_part(m, '_', 1)[3]), 0) - 47, 0) * 1936
         + coalesce(nullif(ascii(split_part(m, '_', 1)[4]), 0) - 47, 0) * 85184
        )::BIGINT * 2199023255552 + split_part(m, '_', 2)::BIGINT
    ELSE error('pinkward: unexpected match id ' || m || ' (expected PLATFORM_NUMBER, see src/keys.rs)')
END;
CREATE OR REPLACE MACRO pw_match_id(k) AS
    concat_ws('', chr(((k >> 41) % 44 + 47)::INTEGER),
        CASE WHEN (k >> 41) // 44 % 44 > 0 THEN chr(((k >> 41) // 44 % 44 + 47)::INTEGER) END,
        CASE WHEN (k >> 41) // 1936 % 44 > 0 THEN chr(((k >> 41) // 1936 % 44 + 47)::INTEGER) END,
        CASE WHEN (k >> 41) // 85184 % 44 > 0 THEN chr(((k >> 41) // 85184 % 44 + 47)::INTEGER) END)
    || '_' || (k & 2199023255551)::VARCHAR;
CREATE OR REPLACE MACRO pw_player_id(p) AS (md5_number_lower(p) & 9223372036854775807)::BIGINT;
";

/// Creates the macros, unless the database already has these ones: replacing them changes the catalog, and the next
/// checkpoint then writes the catalog of every table again (0.4 s on the 15,000 games of `perf-check`).
pub fn install(conn: &duckdb::Connection) -> duckdb::Result<()> {
    // FNV-1a: the same in every build, unlike std's hasher.
    let version = MACROS.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    });
    let version = format!("{version:016x}");
    let installed: Option<String> = conn
        .query_row("SELECT pw_macros_version()", [], |r| r.get(0))
        .ok();
    if installed.as_deref() != Some(version.as_str()) {
        conn.execute_batch(&format!(
            "{MACROS}\nCREATE OR REPLACE MACRO pw_macros_version() AS '{version}';"
        ))?;
    }
    Ok(())
}

/// A key column of the models computed from a column of the flat tables: `(key, flat column, macro)`.
const DERIVED: &[(&str, &str, &str)] = &[
    ("match_key", "match_id", "pw_match_key"),
    ("player_id", "puuid", "pw_player_id"),
];

/// The column of the flat tables a key is read from: itself, or the one it is derived from.
pub fn source(key: &str) -> &str {
    DERIVED
        .iter()
        .find(|(k, _, _)| k.eq_ignore_ascii_case(key))
        .map_or(key, |(_, s, _)| s)
}

/// The value of `key` for the flat column value `expr`.
pub fn derive(key: &str, expr: &str) -> String {
    match DERIVED.iter().find(|(k, _, _)| k.eq_ignore_ascii_case(key)) {
        Some((_, _, f)) => format!("{f}({expr})"),
        None => expr.to_string(),
    }
}

/// A game is collected once, in one lot: the rows of a game key all come in the same lot, and an incremental model
/// keyed by it only computes the new lots. Any other key (`player_id`) spans lots: a model keyed by it computes again,
/// in full, the keys found in the new lots.
pub fn per_lot(key: &str) -> bool {
    source(key).eq_ignore_ascii_case("match_id")
}

/// Derived keys are integers: written as literals without quotes.
pub fn is_integer(key: &str) -> bool {
    DERIVED.iter().any(|(k, _, _)| k.eq_ignore_ascii_case(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckdb::Connection;

    #[test]
    fn match_keys_round_trip_and_reject_other_shapes() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(MACROS).unwrap();
        for id in [
            "EUW1_7612345678",
            "KR_8012345678",
            "NA1_5",
            "TR1_999999999999",
            "0A_1",
        ] {
            let back: String = c
                .query_row(
                    &format!("SELECT pw_match_id(pw_match_key('{id}'))"),
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(back, id);
        }
        // two platforms with the same number differ, and the number orders keys within a platform
        let ok: bool = c
            .query_row(
                "SELECT pw_match_key('EUW1_10') <> pw_match_key('EUN1_10') AND pw_match_key('EUW1_9') < pw_match_key('EUW1_10') AND pw_match_key('ZZZZ_999999999999') > 0",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(ok);
        for bad in [
            "euw1_1",
            "EUW1_",
            "EUWXX_1",
            "EUW1_0123",
            "EUW1_1234567890123",
            "EUW1-1",
        ] {
            assert!(
                c.query_row(&format!("SELECT pw_match_key('{bad}')"), [], |r| r
                    .get::<_, i64>(0))
                    .is_err(),
                "{bad}"
            );
        }
        let null: Option<i64> = c
            .query_row("SELECT pw_match_key(NULL)", [], |r| r.get(0))
            .unwrap();
        assert_eq!(null, None);
    }

    #[test]
    fn player_ids_are_positive_and_stable() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(MACROS).unwrap();
        let (a, b): (i64, i64) = c
            .query_row(
                "SELECT pw_player_id('puuid-1'), pw_player_id('puuid-2')",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(a > 0 && b > 0 && a != b);
        // MD5 does not depend on the DuckDB version: the value is fixed
        let fixed: i64 = c
            .query_row("SELECT pw_player_id('x')", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fixed, 2767281742620838133);
    }
}
