//! Images that the tests build themselves.

use testcontainers::runners::AsyncBuilder;
use testcontainers::{GenericBuildableImage, GenericImage};

const ATTEMPTS: usize = 3;

// @NOTE: Docker's builder now and then drops a finished build with "bytes remaining on stream".
pub async fn build(name: &str, tag: &str, dockerfile: &str) -> GenericImage {
    let mut failures = Vec::new();
    for _ in 0..ATTEMPTS {
        let image = GenericBuildableImage::new(name, tag).with_dockerfile_string(dockerfile);
        match image.build_image().await {
            Ok(built) => return built,
            Err(error) => failures.push(error.to_string()),
        }
    }
    panic!("could not build {name}:{tag}: {failures:#?}");
}
