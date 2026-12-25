{
  description = "Keyboard-driven terminal spreadsheet on DuckDB";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAll (pkgs: rec {
        rustydata = pkgs.callPackage ./package.nix { };
        default = rustydata;
      });
      # adds pkgs.rustydata, for a NixOS or home-manager configuration
      overlays.default = final: prev: { rustydata = final.callPackage ./package.nix { }; };
    };
}
