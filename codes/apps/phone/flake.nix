{
  description = "SpectreOS Phone & SIP VoIP dialer built on libbhoo and spectre-telephony";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/b6018f87da91d19d0ab4cf979885689b469cdd41";
    libbhoo = {
      url = "path:../../libs/libbhoo";
      flake = false;
    };
    spectre-telephony = {
      url = "path:../../libs/spectre-telephony";
      flake = false;
    };
  };

  outputs = { self, nixpkgs, libbhoo, spectre-telephony }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forSystems = f: nixpkgs.lib.genAttrs systems (system: f system);
      version = nixpkgs.lib.strings.trim (builtins.readFile ./.version);
    in {
      packages = forSystems (system:
        let
          pkgs = import nixpkgs { inherit system; };
          runtimeLibs = with pkgs; [
            libglvnd
            mesa
            wayland
            libxkbcommon
          ];
          src = pkgs.runCommand "spectre-phone-src" { } ''
            mkdir -p $out/codes/apps/phone $out/codes/libs/libbhoo $out/codes/libs/spectre-telephony
            cp -r ${self}/. $out/codes/apps/phone/
            cp -r ${libbhoo}/. $out/codes/libs/libbhoo/
            cp -r ${spectre-telephony}/. $out/codes/libs/spectre-telephony/
          '';
          spectre-phone = pkgs.rustPlatform.buildRustPackage {
            pname = "spectre-phone";
            inherit version src;
            sourceRoot = "${src.name}/codes/apps/phone";
            cargoLock.lockFile = ./Cargo.lock;
            buildFeatures = [ "wayland" ];
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = runtimeLibs;
            doCheck = false;

            postInstall = ''
              install -Dm644 assets/org.spectreos.Phone.desktop \
                $out/share/applications/org.spectreos.Phone.desktop
              install -Dm644 assets/org.spectreos.Phone.svg \
                $out/share/icons/hicolor/scalable/apps/org.spectreos.Phone.svg
            '';

            meta = with pkgs.lib; {
              description = "SpectreOS Phone & SIP VoIP dialer built on libbhoo and spectre-pjsip";
              license = licenses.gpl3Only;
              platforms = platforms.linux;
              mainProgram = "spectre-phone";
            };
          };
        in {
          default = spectre-phone;
          inherit spectre-phone;
        });

      apps = forSystems (system: {
        default = {
          type = "app";
          program = "${self.packages.${system}.default}/bin/spectre-phone";
        };
      });

      devShells = forSystems (system:
        let
          pkgs = import nixpkgs { inherit system; };
          runtimeLibs = with pkgs; [
            libglvnd
            mesa
            wayland
            libxkbcommon
          ];
        in {
          default = pkgs.mkShell {
            packages = with pkgs; [
              rustc
              cargo
              clippy
              rustfmt
              pkg-config
            ];
            buildInputs = runtimeLibs;
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;
          };
        });
    };
}
