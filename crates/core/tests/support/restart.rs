//! A server of one test's own, which it may restart. The port may change with the restart.

use testcontainers::core::{IntoContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, GenericImage, ImageExt};

use super::subject::Kind;
use super::{PASSWORD, mysql, postgres_image};

pub struct Restartable {
    container: ContainerAsync<GenericImage>,
    inside: u16,
}

impl Restartable {
    pub async fn start(kind: Kind) -> Self {
        let ((name, tag), inside, ready, password) = match kind {
            Kind::Postgres => (
                postgres_image(),
                5432,
                "database system is ready to accept connections",
                ("POSTGRES_PASSWORD", PASSWORD),
            ),
            Kind::MySql => (
                mysql::mysql_image(),
                3306,
                "port: 3306  MySQL Community",
                ("MYSQL_ROOT_PASSWORD", mysql::PASSWORD),
            ),
        };
        let container = GenericImage::new(name, tag)
            .with_exposed_port(inside.tcp())
            .with_wait_for(WaitFor::message_on_stderr(ready))
            .with_env_var(password.0, password.1)
            .start()
            .await
            .unwrap();
        Self { container, inside }
    }

    pub async fn port(&self) -> u16 {
        let port = self.container.get_host_port_ipv4(self.inside.tcp());
        port.await.unwrap()
    }

    pub async fn restart(&self) {
        self.container.stop().await.unwrap();
        self.container.start().await.unwrap();
    }

    pub async fn remove(self) {
        self.container.rm().await.unwrap();
    }
}
