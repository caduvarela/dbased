use std::time::{Duration, Instant};

use crate::{Dialect, may_hold_password};

const ALL: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

fn assert_matches(dialects: &[Dialect], scripts: &[&str]) {
    for &dialect in dialects {
        for script in scripts {
            assert!(may_hold_password(script, dialect), "{dialect:?}: {script}");
        }
    }
}

fn assert_kept(dialects: &[Dialect], scripts: &[&str]) {
    for &dialect in dialects {
        for script in scripts {
            assert!(!may_hold_password(script, dialect), "{dialect:?}: {script}");
        }
    }
}

#[test]
fn identified_in_any_case() {
    assert_matches(
        &ALL,
        &[
            "CREATE USER u IDENTIFIED BY 'fake-secret'",
            "alter user u identified with mysql_native_password by 'fake-secret'",
            "Grant all on d.* to u Identified By 'fake-secret'",
        ],
    );
}

#[test]
fn password_word_before_a_string() {
    assert_matches(
        &ALL,
        &[
            "ALTER ROLE app PASSWORD 'fake-secret'",
            "alter role app with encrypted password 'fake-secret';",
            "CHANGE REPLICATION SOURCE TO SOURCE_PASSWORD = 'fake-secret'",
            "select * from users where password = 'fake-secret'",
            "select * from users u where u.Password='fake-secret'",
            "SELECT PASSWORD('fake-secret')",
            "select old_password ( 'fake-secret' )",
            "SET PASSWORD = 'fake-secret'",
            "select 1;\nalter role app password 'fake-secret';\nselect 2",
            "ALTER ROLE app PASSWORD/* why */'fake-secret'",
            "ALTER ROLE app PASSWORD -- why\n = /* and */ 'fake-secret'",
            "ALTER ROLE app PASSWORD N'fake-secret'",
            "ALTER ROLE app PASSWORD 'unterminated",
        ],
    );
}

#[test]
fn other_spellings_of_the_assignment() {
    assert_matches(
        &[Dialect::Postgres, Dialect::MySql],
        &["set password := 'fake-secret'"],
    );
    assert_matches(
        &[Dialect::Sqlite],
        &["select 1 where password == 'fake-secret'"],
    );
}

#[test]
fn password_value_in_dialect_strings() {
    assert_matches(
        &[Dialect::Postgres],
        &[
            "ALTER ROLE app PASSWORD E'fake\\'secret'",
            "ALTER ROLE app PASSWORD $$fake-secret$$",
            "ALTER ROLE app PASSWORD $tag$fake-secret",
            "ALTER ROLE app PASSWORD U&'fake-secret'",
            "select * from users where \"Password\" = 'fake-secret'",
        ],
    );
    assert_matches(
        &[Dialect::MySql],
        &[
            "SET PASSWORD = \"fake-secret\"",
            "select * from users where `password` = \"fake-secret\"",
            "select * from users where password = _utf8mb4'fake-secret'",
            "select * from users where password = X'00ff'",
        ],
    );
    assert_matches(
        &[Dialect::Sqlite],
        &["select * from users where [password] = 'fake-secret'"],
    );
}

#[test]
fn set_password_for_an_account() {
    assert_matches(
        &[Dialect::MySql],
        &[
            "SET PASSWORD FOR 'u'@'h' = 'fake-secret'",
            "set password for u@localhost='fake-secret'",
            "SET PASSWORD FOR `u`@`%` = \"fake-secret\"",
            "SET PASSWORD FOR CURRENT_USER() = 'fake-secret'",
            "SET PASSWORD /* x */ FOR 'u'@'h' = PASSWORD('fake-secret')",
        ],
    );
    assert_kept(
        &[Dialect::MySql],
        &[
            "SET PASSWORD FOR 'u'@'h' TO RANDOM",
            "select password for update",
            "select password from t for update; set @a = 'x'",
        ],
    );
}

#[test]
fn connection_strings_and_urls() {
    assert_matches(
        &ALL,
        &[
            "CREATE SUBSCRIPTION s CONNECTION 'host=h password=fake-secret' PUBLICATION p",
            "select dblink('dbname=d PWD = fake-secret', 'select 1')",
            "select 'Server=h;Password  =fake-secret;'",
            "select 'postgres://app:fake-secret@db.invalid/d'",
            "select 'redis://:fake-secret@db.invalid'",
            "select 'mysql://app:fake@secret@db.invalid:3306/d'",
            "select 'see postgres://db.invalid/ or amqp://app:fake-secret@mq.invalid'",
        ],
    );
    assert_matches(&[Dialect::Postgres], &["select $$ password=fake-secret $$"]);
    assert_matches(&[Dialect::MySql], &["select \"pwd=fake-secret\""]);
}

#[test]
fn harmless_scripts_are_kept() {
    assert_kept(
        &ALL,
        &[
            "",
            "select * from users where password_hash = 1",
            "select * from users order by password",
            "select password, name from users",
            "select * from users where password is null",
            "update users set password = ? where id = 1",
            "insert into users (password) values ('fake-secret')",
            "select 'password', 'identified', 'the password is lost'",
            "select 1 -- IDENTIFIED BY password 'fake-secret'",
            "select 1 /* password = 'fake-secret' password=x */",
            "select 'http://db.invalid/path@x'",
            "select 'http://db.invalid:8080/a:b@c'",
            "select 'http://app@db.invalid', 'http://[::1]:80/'",
            "select 'mailto:app@db.invalid'",
        ],
    );
    assert_kept(&[Dialect::MySql], &["select 1 # password 'fake-secret'"]);
}

#[test]
fn executable_comments_are_sql_on_mysql_only() {
    let scripts = [
        "/*! ALTER USER u IDENTIFIED BY 'fake-secret' */",
        "/*!50700 SET PASSWORD = 'fake-secret' */",
        "/*M!100100 SET PASSWORD = 'fake-secret' */",
        "SET /*!50000 PASSWORD */ = 'fake-secret'",
        "select 1 /*! , 'pwd=fake-secret'",
    ];
    assert_matches(&[Dialect::MySql], &scripts);
    assert_kept(&[Dialect::Postgres, Dialect::Sqlite], &scripts);
    assert_matches(&[Dialect::MySql], &["SET PASSWORD /*!= */ 'fake-secret'"]);
    assert_matches(
        &[Dialect::MySql],
        &["select password /*! , */ , 1; SET PASSWORD = /*!'fake-secret'*/"],
    );
    assert_kept(
        &[Dialect::MySql],
        &[
            "select /*!40001 SQL_NO_CACHE */ password from users",
            "select '/*!', password from users /* 'fake-secret' */",
        ],
    );
}

#[test]
fn no_prefix_panics() {
    let script = "SET PASSWORD FOR 'é'@'h' = N'ü'; /*M!1 x */ /*! U&'://a:é@' $t$ pwd= $t$ [ \"";
    for dialect in ALL {
        for (end, _) in script.char_indices() {
            may_hold_password(&script[..end], dialect);
            may_hold_password(&script[end..], dialect);
        }
    }
}

#[test]
fn hostile_text_takes_linear_time() {
    const SIZE: usize = 256 * 1024;
    let units = [
        "/*!",
        "/*M!1",
        "/*! */",
        "/*",
        "'",
        "$a",
        "$a$",
        "password ",
        "set password for ",
        "'://a:",
        "://",
        "password  ",
        "pwd ",
        "[",
        "\"",
    ];
    let mut scripts: Vec<String> = units
        .iter()
        .map(|unit| unit.repeat(SIZE / unit.len()))
        .collect();
    for unit in ["password ", "pwd", "://", "://a:", "@"] {
        scripts.push(format!("select '{}'", unit.repeat(SIZE / unit.len())));
    }
    let started = Instant::now();
    for dialect in ALL {
        for script in &scripts {
            may_hold_password(script, dialect);
        }
    }
    // @NOTE: generous for a slow runner; a quadratic pass would take many minutes.
    assert!(started.elapsed() < Duration::from_secs(60));
}

#[test]
fn the_body_of_a_do_block_is_read_as_sql() {
    let postgres = Dialect::Postgres;
    for script in [
        "do $$ begin alter role r password 'fake'; end $$",
        "do $body$ begin execute $q$alter role r password 'fake'$q$; end $body$",
        "do $$ begin alter role r password 'fake'; end",
    ] {
        assert!(may_hold_password(script, postgres), "{script}");
    }
    for script in [
        "do $$ begin -- password 'fake'\n perform 1; end $$",
        "select $$$$",
        "select $a$",
    ] {
        assert!(!may_hold_password(script, postgres), "{script}");
    }
}
