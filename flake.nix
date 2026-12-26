{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";

  outputs = { nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin"
      ];
      forAll = f: nixpkgs.lib.genAttrs systems
        (system: f nixpkgs.legacyPackages.${system});
      cargo = builtins.fromTOML (builtins.readFile ./Cargo.toml);
    in {
      devShells = forAll (pkgs: {
        default = import ./shell.nix { inherit pkgs; };
      });
      packages = forAll (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "tymaat";
          version = cargo.package.version;
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;
          nativeBuildInputs = [ pkgs.installShellFiles ];
          # the tests need a terminal, git and a fake agent: they run in
          # the development shell, not in the sandbox of the build
          doCheck = false;
          # one binary; tym is a link to it, and the completion registers
          # both names
          postInstall = ''
            ln -s tymaat $out/bin/tym
            for name in tym tymaat; do
              installShellCompletion --cmd $name \
                --bash <($out/bin/tymaat completion bash) \
                --zsh <($out/bin/tymaat completion zsh) \
                --fish <($out/bin/tymaat completion fish)
            done
            install -Dm644 editors/neovim/tymaat.lua \
              $out/share/nvim/site/plugin/tymaat.lua
            install -Dm644 editors/vim/ftdetect/tymaat.vim \
              $out/share/vim-plugins/tymaat/ftdetect/tymaat.vim
            install -Dm644 editors/vim/syntax/tymaat.vim \
              $out/share/vim-plugins/tymaat/syntax/tymaat.vim
            install -Dm644 editors/vim/plugin/tymaat.vim \
              $out/share/vim-plugins/tymaat/plugin/tymaat.vim
            install -Dm644 editors/emacs/tymaat-mode.el \
              $out/share/emacs/site-lisp/tymaat-mode.el
          '';
          meta.mainProgram = "tym";
        };
      });
    };
}
