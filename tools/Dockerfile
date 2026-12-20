# The generator and leakcheck, in one image.
FROM rust:1.99.1-slim-trixie AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked && \
    cp target/release/generator target/release/leakcheck /usr/local/bin/

FROM debian:trixie-slim
COPY --from=build /usr/local/bin/generator /usr/local/bin/leakcheck /usr/local/bin/
USER 65534
ENTRYPOINT ["generator"]
