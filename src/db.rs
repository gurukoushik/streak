use chrono::Datelike;
use chrono::{self, DateTime, FixedOffset};
use rusqlite::{Connection, Result};
use std::env;
use std::fmt;
use std::fs;
use std::io::{Error, ErrorKind};
use std::str::FromStr;

pub static STREAKS_DB_NAME: &str = "streaks.db";
pub static STREAKS_TABLE_NAME: &str = "streaks";
pub static STREAKS_LOG_TABLE_NAME: &str = "streakslog";

#[derive(Debug, PartialEq)]
pub enum StreakFrequency {
    Alldays,
    Weekdays,
    Weekends,
}

impl FromStr for StreakFrequency {
    type Err = ();

    fn from_str(input: &str) -> Result<StreakFrequency, Self::Err> {
        match input {
            "Alldays" => Ok(StreakFrequency::Alldays),
            "Weekdays" => Ok(StreakFrequency::Weekdays),
            "Weekends" => Ok(StreakFrequency::Weekends),
            _ => Err(()),
        }
    }
}

impl fmt::Display for StreakFrequency {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            StreakFrequency::Alldays => write!(f, "Alldays"),
            StreakFrequency::Weekdays => write!(f, "Weekdays"),
            StreakFrequency::Weekends => write!(f, "Weekends"),
        }
    }
}

#[derive(Debug)]
pub struct Streak {
    id: i32,
    pub name: String,
    pub frequency: StreakFrequency,
}

pub fn get_db_path() -> String {
    let home = env::var("HOME").expect("HOME environment variable not set!");
    let db_dir = format!("{}/.streak/", home);
    fs::create_dir_all(&db_dir).expect("Failed to create streak directory!");
    format!("{}{}", db_dir, STREAKS_DB_NAME)
}

pub fn get_db_connection(db_path: &str) -> Connection {
    Connection::open(db_path).unwrap_or_else(|_| panic!("DB at {db_path} failed to connect!"))
}

pub fn init_streaks_db(conn: &Connection) {
    create_streaks_table_if_not_exists(conn, STREAKS_TABLE_NAME);
    create_streaks_log_table_if_not_exists(conn, STREAKS_LOG_TABLE_NAME);
}

pub fn create_streaks_table_if_not_exists(conn: &Connection, table_name: &str) {
    let query = format!(
        "CREATE TABLE IF NOT EXISTS {} (
        id INTEGER PRIMARY KEY,
        name TEXT UNIQUE,
        frequency TEXT
    )",
        table_name
    );
    conn.execute(query.as_str(), [])
        .expect("Failed to create table");
}

pub fn create_streaks_log_table_if_not_exists(conn: &Connection, table_name: &str) {
    let query = format!(
        "CREATE TABLE IF NOT EXISTS {} (
        id INTEGER PRIMARY KEY,
        streak_id INTEGER,
        name TEXT,
        timestamp_utc DATETIME
    )",
        table_name
    );
    conn.execute(query.as_str(), [])
        .expect("Failed to create table");
}

pub fn create_streak(conn: &Connection, name: &str, frequency: &StreakFrequency) {
    conn.execute(
        "INSERT INTO streaks (name, frequency) VALUES (?1, ?2)",
        rusqlite::params![name, frequency.to_string()],
    )
    .expect("Failed to add streak!");
}

pub fn list_streak(conn: &Connection) -> Result<Vec<Streak>> {
    let query = "SELECT id, name, frequency FROM streaks";
    let mut stmt = conn.prepare(query).expect("Failed to run query!");
    let entries = stmt
        .query_map([], |row| {
            Ok(Streak {
                id: row.get(0)?,
                name: row.get(1)?,
                frequency: StreakFrequency::from_str(row.get::<_, String>(2)?.as_str()).unwrap(),
            })
        })
        .expect("Failed to extract entries!")
        .collect::<Result<Vec<_>>>();
    entries
}

pub fn log_streak(conn: &Connection, name: &str) -> Result<String, Error> {
    let mut stmt = conn
        .prepare("SELECT id FROM streaks WHERE name = ?1")
        .expect("Streak query failed to prepare!");
    let id_list: Vec<i32> = stmt
        .query_map(rusqlite::params![name], |row| row.get::<usize, i32>(0))
        .expect("Failed to query streaks!")
        .filter_map(|r| r.ok())
        .collect();

    if !id_list.is_empty() {
        let current_timestamp = chrono::offset::Utc::now();
        conn.execute(
            "INSERT INTO streakslog (name, streak_id, timestamp_utc) VALUES (?1, ?2, ?3)",
            rusqlite::params![name, id_list[0], current_timestamp.to_rfc3339()],
        )
        .expect("Failed to log streak!");
        Ok(current_timestamp.to_rfc3339())
    } else {
        Err(Error::new(
            ErrorKind::InvalidInput,
            format!("No streak with name {}!", name),
        ))
    }
}

pub fn remind_streaks(conn: &Connection) -> Vec<Streak> {
    let today = chrono::offset::Utc::now().format("%Y-%m-%d").to_string();
    let mut stmt = conn
        .prepare("SELECT streak_id FROM streakslog WHERE substr(timestamp_utc, 1, 10) = ?1")
        .expect("Failed to run query!");
    let logged_streaks: Vec<i32> = stmt
        .query_map(rusqlite::params![today], |row| row.get::<_, i32>(0))
        .expect("Failed to extract entries!")
        .collect::<Result<Vec<_>>>()
        .expect("Failed to get logged streaks!");
    let all_streaks = list_streak(conn).expect("Failed to get all streaks!");

    all_streaks
        .into_iter()
        .filter(|streak| !logged_streaks.contains(&streak.id))
        .collect()
}

// Get how many days in a row a streak has been logged
pub fn get_streak_count(conn: &Connection, streak_name: &str) -> i32 {
    let mut stmt = conn
        .prepare(
            "SELECT timestamp_utc FROM streakslog WHERE name = ?1 ORDER BY timestamp_utc DESC",
        )
        .expect("Failed to run query!");
    let streak_timestamps: Vec<chrono::DateTime<FixedOffset>> = stmt
        .query_map(rusqlite::params![streak_name], |row| {
            Ok(chrono::DateTime::parse_from_rfc3339(
                row.get::<_, String>(0)?.as_str(),
            ))
        })
        .expect("Failed to extract entries!")
        .collect::<Result<Vec<_>>>()
        .expect("Failed to get streak timestamps!")
        .into_iter()
        .filter_map(Result::ok)
        .collect();

    // Get the frequency corresponding to the streak name from the streaks table
    let mut stmt = conn
        .prepare("SELECT frequency FROM streaks WHERE name = ?1")
        .expect("Failed to run query!");
    let frequency: Vec<String> = stmt
        .query_map(rusqlite::params![streak_name], |row| {
            Ok(row.get::<_, String>(0)?)
        })
        .expect("Failed to extract entries!")
        .collect::<Result<Vec<_>>>()
        .expect("Failed to get streak frequency!");
    let streak_frequency = StreakFrequency::from_str(frequency[0].as_str()).unwrap();

    let current_timestamp = chrono::offset::Utc::now();
    calculate_streak_count(
        streak_timestamps,
        current_timestamp.into(),
        streak_frequency,
    )
}

pub fn calculate_streak_count(
    timestamps: Vec<DateTime<FixedOffset>>,
    current_timestamp: DateTime<FixedOffset>,
    streak_frequency: StreakFrequency,
) -> i32 {
    if timestamps.is_empty() {
        return 0;
    }

    let mut timestamp = current_timestamp;
    let mut streak_count = 0;

    // TODO: handle weekend freq
    for ts in timestamps {
        let duration = timestamp.signed_duration_since(ts);
        if duration.num_days() == 0 {
            if streak_count == 0 {
                streak_count = 1;
            }
        } else if duration.num_days() == 1 {
            streak_count += 1;
        } else {
            if streak_frequency == StreakFrequency::Weekdays {
                if is_skipping_weekend(ts, timestamp) {
                    streak_count += 1;
                    continue;
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        timestamp = ts.into();
    }

    streak_count
}

pub fn is_skipping_weekend(
    t1: chrono::DateTime<FixedOffset>,
    t2: chrono::DateTime<FixedOffset>,
) -> bool {
    let duration = t2.signed_duration_since(t1);
    match duration.num_days() {
        3 => t1.weekday() == chrono::Weekday::Fri && t2.weekday() == chrono::Weekday::Mon,
        2 => {
            (t1.weekday() == chrono::Weekday::Fri && t2.weekday() == chrono::Weekday::Sun)
                || (t1.weekday() == chrono::Weekday::Sat && t2.weekday() == chrono::Weekday::Mon)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_streak_count_1() {
        let current_timestamp =
            chrono::DateTime::parse_from_rfc3339("2021-01-13T00:00:00+00:00").unwrap();
        let timestamps = vec![
            chrono::DateTime::parse_from_rfc3339("2021-01-13T00:00:00+00:00").unwrap(),
            chrono::DateTime::parse_from_rfc3339("2021-01-12T00:00:00+00:00").unwrap(),
            chrono::DateTime::parse_from_rfc3339("2021-01-11T00:00:00+00:00").unwrap(),
            chrono::DateTime::parse_from_rfc3339("2021-01-01T00:00:00+00:00").unwrap(),
        ];
        assert_eq!(
            calculate_streak_count(timestamps, current_timestamp, StreakFrequency::Alldays),
            3
        );
    }

    #[test]
    fn test_streak_count_2() {
        let current_timestamp =
            chrono::DateTime::parse_from_rfc3339("2021-01-13T00:00:00+00:00").unwrap();
        let timestamps = vec![
            chrono::DateTime::parse_from_rfc3339("2021-01-12T00:00:00+00:00").unwrap(),
            chrono::DateTime::parse_from_rfc3339("2021-01-10T00:00:00+00:00").unwrap(),
            chrono::DateTime::parse_from_rfc3339("2021-01-09T00:00:00+00:00").unwrap(),
        ];
        assert_eq!(
            calculate_streak_count(timestamps, current_timestamp, StreakFrequency::Alldays),
            1
        );
    }

    #[test]
    fn test_streak_count_3() {
        let current_timestamp =
            chrono::DateTime::parse_from_rfc3339("2021-01-13T00:00:00+00:00").unwrap();
        let timestamps =
            vec![chrono::DateTime::parse_from_rfc3339("2021-01-10T00:00:00+00:00").unwrap()];
        assert_eq!(
            calculate_streak_count(timestamps, current_timestamp, StreakFrequency::Alldays),
            0
        );
    }

    #[test]
    fn test_streak_count_4() {
        let current_timestamp =
            chrono::DateTime::parse_from_rfc3339("2023-11-01T00:00:01+00:00").unwrap();
        let timestamps = vec![
            chrono::DateTime::parse_from_rfc3339("2023-10-31T00:00:01+00:00").unwrap(),
            chrono::DateTime::parse_from_rfc3339("2023-10-30T00:00:01+00:00").unwrap(),
            chrono::DateTime::parse_from_rfc3339("2023-10-27T00:00:01+00:00").unwrap(),
        ];
        assert_eq!(
            calculate_streak_count(timestamps, current_timestamp, StreakFrequency::Weekdays),
            3
        );
    }

    #[test]
    fn test_streak_count_5() {
        let current_timestamp =
            chrono::DateTime::parse_from_rfc3339("2023-11-01T00:00:01+00:00").unwrap();
        let timestamps = vec![
            chrono::DateTime::parse_from_rfc3339("2023-10-31T00:00:01+00:00").unwrap(),
            chrono::DateTime::parse_from_rfc3339("2023-10-30T00:00:01+00:00").unwrap(),
            chrono::DateTime::parse_from_rfc3339("2023-10-29T00:00:01+00:00").unwrap(),
            chrono::DateTime::parse_from_rfc3339("2023-10-27T00:00:01+00:00").unwrap(),
        ];
        assert_eq!(
            calculate_streak_count(timestamps, current_timestamp, StreakFrequency::Weekdays),
            4
        );
    }
}
