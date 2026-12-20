# Build environment: mkShell brings gcc/g++ (needed to compile the bundled DuckDB).
{ pkgs ? import <nixpkgs> { } }:
pkgs.mkShell {
  packages = [ pkgs.cargo pkgs.rustc pkgs.clippy ];
}
