# SigmaOS-mk-build-deps

mk-build-deps(1)-compatible build-dependency installer: parses
`debian/control`, resolves Build-Depends alternatives/arch/profile
qualifiers, and produces the apt-get/aptitude install command.

- **Category:** System / Packaging
- **Engine:** rust
- **Tier:** 2
- **Language:** Rust
- **Provides:** component

Part of the [SigmaOS](https://github.com/AaryanSinghChauhan09/SigmaOS)
multi-repository component ecosystem.

## Usage

```sh
mk-build-deps [--arch=ARCH] [--profile=P[,P]] [--tool=apt-get|aptitude] \
              [--install|--print] debian/control
```

Default action prints the resolved install command; `--print` lists
package names; `--install` executes it.

## Build & Test

```sh
cargo build
cargo test
```

## License

GPL-3.0-or-later — see [LICENSE](LICENSE).
