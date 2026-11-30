# infinity-setup Docker test harness

Runs `infinity-setup` inside ephemeral containers for each supported
distribution, so `plan` and `apply` can be tested without touching the host.

## Layout

- `Dockerfile` — multi-stage build: compiles the Rust binary on a Debian
  bookworm base (old enough glibc to run everywhere), then copies it plus the
  `templates/` and a test manifest into a target-distribution image.
- `docker-compose.yml` — one service per distribution.
- `test.isetup` — a minimal manifest used by the containers.

## Usage

From this directory:

```bash
# Build all four images (first build compiles the Rust crate)
docker compose build

# Inspect what each distribution would run (no changes made)
docker compose run --rm fedora plan test.isetup
docker compose run --rm debian plan test.isetup
docker compose run --rm ubuntu plan test.isetup
docker compose run --rm arch   plan test.isetup

# Actually apply the manifest inside a container (installs packages there)
docker compose run --rm fedora apply test.isetup
```

## Notes

- `apply` needs `sudo`; the images install it and the container runs as root,
  so `sudo` works without a password.
- The base images are pinned (`fedora:41`, `debian:bookworm`, `ubuntu:24.04`,
  `archlinux:latest`); update them here to test newer releases.
- The compiled binary targets the build host architecture (`x86_64`); run on a
  matching-architecture host.
