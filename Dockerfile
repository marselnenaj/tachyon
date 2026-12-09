# syntax=docker/dockerfile:1

# Build a static binary against musl, so the final image needs nothing beside it.
FROM rust:1-alpine AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
    && cp target/release/tachyon /tachyon

FROM scratch
COPY --from=build /tachyon /tachyon
USER 65534:65534
EXPOSE 8789
VOLUME ["/data"]
ENTRYPOINT ["/tachyon"]
CMD ["serve", "--data", "/data", "--listen", "0.0.0.0:8789"]
