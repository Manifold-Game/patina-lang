Patina @VERSION@ for @TARGET@
=============================

Patina is the language Manifold mods are written in. This folder is its creator
toolchain: everything needed to check, build, format, edit and publish a mod.

  bin/patina      the compiler, the formatter (patina fmt) and the language server
                  (patina lsp, for an editor)
  bin/cargo-mod   Manifold's packer, which patina publish runs (you never run it yourself)
  sdk/@TRACK@/       the Manifold SDK @TRACK@ host bundle mods are checked against (engine @ENGINE@)

Install: run ./install.sh (Linux, macOS) or install.ps1 (Windows). It checks every file
against MANIFEST.sha256 first. Then:

  patina --version             what is installed
  patina check <mod folder>    check a mod against its SDK ([package] sdk in mod.toml)
  patina build <mod folder>    build its component for a development session
  patina fmt [--check] <paths> format scripts
  patina publish <mod folder>  build it to ship and pack <id>.mod

No engine checkout, cargo, Node or jco is needed. Publishing still runs the packer's
browser parity gate, which needs Node and Chromium until it can run elsewhere.

Built from patina @COMMIT@.
