use crate::Dialect;

pub struct Kept {
    pub save: &'static str,
    pub restore: &'static str,
}

pub const MYSQL_TIME_ZONE: Kept = Kept {
    save: "SET @raica_time_zone = @@time_zone",
    restore: "SET time_zone = @raica_time_zone",
};
pub const MYSQL_SQL_MODE: Kept = Kept {
    save: "SET @raica_sql_mode = @@sql_mode",
    restore: "SET sql_mode = @raica_sql_mode",
};
pub const MYSQL_CHARACTER_SET: Kept = Kept {
    save: "SET @raica_client = @@character_set_client, \
           @raica_results = @@character_set_results, \
           @raica_collation = @@collation_connection",
    restore: "SET character_set_client = @raica_client, \
              character_set_results = @raica_results, \
              collation_connection = @raica_collation",
};
pub const POSTGRES_ENCODING: Kept = Kept {
    save: "SELECT set_config('raica.client_encoding', current_setting('client_encoding'), false) \
           AS client_encoding_saved",
    restore: "SELECT set_config('client_encoding', coalesce(nullif(current_setting(\
              'raica.client_encoding', true), ''), current_setting('client_encoding')), false) \
              AS client_encoding_restored",
};

const EVERY_KEPT: [(Dialect, Kept); 4] = [
    (Dialect::Mysql, MYSQL_TIME_ZONE),
    (Dialect::Mysql, MYSQL_SQL_MODE),
    (Dialect::Mysql, MYSQL_CHARACTER_SET),
    (Dialect::Postgres, POSTGRES_ENCODING),
];

pub fn left_changed(dialect: Dialect, statements: &[&str], ran: usize) -> Vec<&'static str> {
    let (done, rest) = statements.split_at(ran.min(statements.len()));
    let written = |among: &[&str], wanted: &str| {
        among
            .iter()
            .any(|statement| statement.trim().trim_end_matches(';') == wanted)
    };
    EVERY_KEPT
        .iter()
        .filter(|(of, kept)| {
            *of == dialect && written(done, kept.save) && written(rest, kept.restore)
        })
        .map(|(_, kept)| kept.restore)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_setting_that_was_saved_and_not_yet_restored_is_left_changed() {
        let script = [
            MYSQL_SQL_MODE.save,
            "SET sql_mode = ''",
            MYSQL_TIME_ZONE.save,
            "SET time_zone = '+00:00'",
            "DELETE FROM t WHERE id = 1",
            MYSQL_TIME_ZONE.restore,
            MYSQL_SQL_MODE.restore,
        ];
        let left = |ran| left_changed(Dialect::Mysql, &script, ran);
        assert!(left(0).is_empty());
        assert_eq!(left(1), [MYSQL_SQL_MODE.restore]);
        assert_eq!(left(4), [MYSQL_TIME_ZONE.restore, MYSQL_SQL_MODE.restore]);
        assert_eq!(left(6), [MYSQL_SQL_MODE.restore]);
        assert!(left(7).is_empty());
        assert!(left_changed(Dialect::Postgres, &script, 4).is_empty());
        assert!(left_changed(Dialect::Mysql, &script[..5], 4).is_empty());
    }

    #[test]
    fn oracle_keeps_no_session_setting() {
        let script = [
            "ALTER SESSION SET NLS_DATE_FORMAT = 'YYYY-MM-DD'",
            "SELECT 1 FROM DUAL",
        ];
        assert!(left_changed(Dialect::Oracle, &script, 0).is_empty());
        assert!(left_changed(Dialect::Oracle, &script, 1).is_empty());
        assert!(left_changed(Dialect::Oracle, &script, 2).is_empty());
    }

    #[test]
    fn mongo_and_redis_keep_no_session_setting() {
        for dialect in [Dialect::Mongo, Dialect::Redis] {
            let script = [
                MYSQL_SQL_MODE.save,
                MYSQL_TIME_ZONE.save,
                MYSQL_SQL_MODE.restore,
                MYSQL_TIME_ZONE.restore,
                "GET key",
                r#"{"collection":"users"}"#,
            ];
            for ran in 0..=script.len() {
                assert!(
                    left_changed(dialect, &script, ran).is_empty(),
                    "{dialect:?} {ran}"
                );
            }
        }
    }
}
