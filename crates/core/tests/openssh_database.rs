#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The whole Core through a real OpenSSH server in a container, to real Postgres and MySQL.

#[allow(dead_code)]
#[path = "support/certificates.rs"]
mod certificates;
#[allow(dead_code)]
#[path = "support/rig.rs"]
mod rig;
#[path = "support/ssh.rs"]
mod ssh;
#[path = "support/ssh_database.rs"]
mod ssh_database;
#[path = "support/ssh_flows.rs"]
mod ssh_flows;

use std::sync::Arc;
use std::time::Duration;

use certificates::{DATABASES, PASSWORD, server};
use dbased_commands::TlsMode;
use rig::Rig;
use ssh::{Isolated, save, trust_and_connect};
use testcontainers::core::{Host, IntoContainerPort, WaitFor};
use testcontainers::runners::{AsyncBuilder, AsyncRunner};
use testcontainers::{GenericBuildableImage, ImageExt};

const DOCKERFILE: &str = include_str!("fixtures/openssh.Dockerfile");
/// The machine running the containers, where the databases' ports are.
const OUTSIDE: &str = "host.docker.internal";

#[tokio::test(flavor = "multi_thread")]
async fn openssh_carries_everything_to_postgres_and_mysql() {
    let image = GenericBuildableImage::new("dbased-test-openssh-core", "1")
        .with_dockerfile_string(DOCKERFILE)
        .build_image()
        .await
        .unwrap();
    let container = image
        .with_exposed_port(22.tcp())
        .with_wait_for(WaitFor::message_on_stderr("Server listening"))
        .with_host(OUTSIDE, Host::HostGateway)
        .with_startup_timeout(Duration::from_secs(120))
        .start()
        .await
        .unwrap();
    let ssh_port = container.get_host_port_ipv4(22.tcp()).await.unwrap();

    for kind in DATABASES {
        let database = server(kind);
        let _shown = database.show("good").await;
        let mut rig = Rig::start_with(Arc::new(Isolated::new())).await;
        let settings = ssh_database::settings(&database, ssh_port, OUTSIDE, TlsMode::Require);
        let id = save(&mut rig, settings, PASSWORD).await;
        trust_and_connect(&mut rig, id).await;

        ssh_flows::everything(&mut rig, id, &database).await;
        rig.close().await;
    }
}
