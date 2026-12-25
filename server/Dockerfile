# A static program and nothing else: about 6 MB.
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
COPY web web
COPY tests/split.json tests/split.json
RUN cargo build --release --locked && mkdir /data

FROM scratch
COPY --from=build /src/target/release/led-server /led-server
COPY --from=build --chown=568:568 /data /data
USER 568:568
ENV LED_BIND=0.0.0.0:8790 LED_DATA=/data
VOLUME /data
EXPOSE 8790
ENTRYPOINT ["/led-server"]
CMD ["serve"]
