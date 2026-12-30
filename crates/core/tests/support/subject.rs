//! One Core tab on a real server and somebody watching that server, for tests that ask the
//! same of Postgres and MySQL.

use std::any::Any;

use dbased_commands::{Endpoint, ServerKind};

use super::footprint::Watcher;
use super::network::Network;
use super::portions::{
    Tab, mysql_tab_at, mysql_with_big, postgres_tab_at, postgres_with_big, server_settings,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Postgres,
    MySql,
}

pub const KINDS: [Kind; 2] = [Kind::Postgres, Kind::MySql];

pub struct Subject {
    pub kind: Kind,
    pub tab: Tab,
    pub watcher: Watcher,
    pub network: Network,
    pub schema: String,
    /// Of the database.
    pub name: String,
    /// Keeps the container.
    _database: Box<dyn Any + Send>,
}

impl Kind {
    /// The table `big` is there, and `target (n INT)`, empty.
    pub async fn open(self, pause: u64) -> Subject {
        let (tab, mut watcher, network, name, database): (_, _, _, String, Box<dyn Any + Send>) =
            match self {
                Self::Postgres => {
                    let database = postgres_with_big().await;
                    let network = Network::to(database.server.port).await;
                    let tab = postgres_tab_at(&database, network.port, pause).await;
                    let watcher = Watcher::postgres(&database).await;
                    (
                        tab,
                        watcher,
                        network,
                        database.name.clone(),
                        Box::new(database),
                    )
                }
                Self::MySql => {
                    let database = mysql_with_big().await;
                    let network = Network::to(database.server.port).await;
                    let tab = mysql_tab_at(&database, network.port, pause).await;
                    let watcher = Watcher::mysql(&database).await;
                    (
                        tab,
                        watcher,
                        network,
                        database.name.clone(),
                        Box::new(database),
                    )
                }
            };
        watcher.admin("CREATE TABLE target (n INT)").await.unwrap();
        let schema = match self {
            Self::Postgres => "public".to_owned(),
            Self::MySql => name.clone(),
        };
        Subject {
            kind: self,
            tab,
            watcher,
            network,
            schema,
            name,
            _database: database,
        }
    }

    /// Another Core on a database that is there already.
    pub async fn join(self, port: u16, database: &str) -> Tab {
        self.join_at("127.0.0.1", port, database).await
    }

    pub async fn join_at(self, host: &str, port: u16, database: &str) -> Tab {
        let (kind, user) = match self {
            Self::Postgres => (ServerKind::Postgres, "postgres"),
            Self::MySql => (ServerKind::MySql, "root"),
        };
        let mut settings = server_settings(kind, port, user, database);
        if let Endpoint::Server(server) = &mut settings.endpoint {
            server.host = host.to_owned();
        }
        Tab::open(settings, Some(super::PASSWORD), 600).await
    }

    pub fn sleep(self, seconds: u32) -> String {
        match self {
            Self::Postgres => format!("SELECT pg_sleep({seconds})"),
            Self::MySql => format!("SELECT SLEEP({seconds})"),
        }
    }
}

impl Subject {
    pub async fn targets(&mut self) -> i64 {
        self.watcher.count("SELECT COUNT(*) FROM target").await
    }
}
