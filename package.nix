# rustydata for Nix: `nix-build`, `nix build`, or `pkgs.callPackage ./package.nix { }`.
# DuckDB is compiled from the sources bundled in the duckdb crate (15-30 minutes the first time).
{ lib, rustPlatform }:

let
  manifest = (lib.importTOML ./Cargo.toml).package;
in
rustPlatform.buildRustPackage {
  pname = manifest.name;
  inherit (manifest) version;

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ];
  };
  cargoLock.lockFile = ./Cargo.lock;

  # the final profile: fat LTO, stripped
  buildType = "dist";
  # the end-to-end tests drive the app in a headless terminal: run them with `cargo test --release`
  doCheck = false;

  meta = {
    inherit (manifest) description;
    homepage = manifest.repository;
    license = lib.licenses.mit;
    mainProgram = "rustydata";
    platforms = lib.platforms.unix;
  };
}
