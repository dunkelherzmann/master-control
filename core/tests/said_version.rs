//! The version every program here says (`mc_core::VERSION`) is the repository's.

#[path = "common/repository.rs"]
mod repository;

#[test]
fn the_version_built_in_is_the_one_counted_from_the_version_file_and_git() {
    assert_eq!(mc_core::VERSION, repository::version());
}
