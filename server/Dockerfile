# A static program and nothing else: about 5 MB. Build it from the top folder:
#   docker build -f server/Dockerfile -t led-server .
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY core core
COPY server server
COPY app app
# the terminal tool is in the same workspace, but nothing of it is needed here
COPY cli/Cargo.toml cli/
RUN mkdir cli/src && touch cli/src/main.rs
RUN cargo build --release --locked -p led-server && mkdir /data

FROM scratch
COPY --from=build /src/target/release/led-server /led-server
COPY --from=build --chown=568:568 /data /data
USER 568:568
ENV LED_BIND=0.0.0.0:8790 LED_DATA=/data
VOLUME /data
EXPOSE 8790
ENTRYPOINT ["/led-server"]
CMD ["serve"]
