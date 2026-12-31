//! PgBouncer with its own Postgres behind it (`fixtures/pgbouncer.Dockerfile`).

use testcontainers::core::{IntoContainerPort, WaitFor};
use testcontainers::runners::{AsyncBuilder, AsyncRunner};
use testcontainers::{ContainerAsync, GenericBuildableImage, GenericImage, ImageExt};

use super::PASSWORD;

const DOCKERFILE: &str = include_str!("../fixtures/pgbouncer.Dockerfile");

#[derive(Debug, Clone, Copy)]
pub enum Release {
    /// The newest the Postgres repository has: it keeps read only apart for each client.
    Current,
    /// Debian's own, older than 1.26: it refuses the startup parameter.
    Previous,
}

/// The container and the port PgBouncer answers on.
pub async fn start(
    release: Release,
    settings: &[(&str, &str)],
) -> (ContainerAsync<GenericImage>, u16) {
    let (tag, package) = match release {
        Release::Current => ("2", " pgbouncer "),
        Release::Previous => ("2-previous", " 'pgbouncer=1.24.*' "),
    };
    let dockerfile = DOCKERFILE.replacen(" pgbouncer ", package, 1);
    let image = GenericBuildableImage::new("dbased-test-pgbouncer", tag)
        .with_dockerfile_string(dockerfile)
        .build_image()
        .await
        .unwrap();
    let mut request = image
        .with_exposed_port(6432.tcp())
        .with_wait_for(WaitFor::message_on_stderr("process up"))
        .with_env_var("POSTGRES_PASSWORD", PASSWORD);
    for (name, value) in settings {
        request = request.with_env_var(*name, *value);
    }
    let container = request.start().await.unwrap();
    let port = container.get_host_port_ipv4(6432.tcp()).await.unwrap();
    (container, port)
}
