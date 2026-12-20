# qedact, and the demo's generator and leakcheck, in one image.
FROM rust:1.99.1-slim-trixie AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked && \
    cp target/release/qedact target/release/generator target/release/leakcheck /usr/local/bin/

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && \
    rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/qedact /usr/local/bin/generator /usr/local/bin/leakcheck /usr/local/bin/
COPY deploy/qedact.toml /etc/qedact/qedact.toml
USER 65534
ENTRYPOINT ["qedact"]
