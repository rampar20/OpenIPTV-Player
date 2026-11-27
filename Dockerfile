# IPTV-Sync Hub. See docs/SYNC_HUB.md.
#
#   docker compose up -d
#
# Everything is compiled here, so the computer needs nothing but Docker.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p openiptv-sync-hub && mkdir /out && cp target/release/iptv-sync-hub /out/

FROM debian:bookworm-slim
# What a registry shows for the image. scripts/docker-push.sh adds the version.
LABEL org.opencontainers.image.title="IPTV-Sync Hub"       org.opencontainers.image.description="Keeps OpenIPTV's playlists and settings the same on every device"       org.opencontainers.image.licenses="MIT OR Apache-2.0"
# Time zones, so TZ works. With no TZ and no host clock mounted, it is UTC.
RUN apt-get update && apt-get install -y --no-install-recommends tzdata && rm -rf /var/lib/apt/lists/* \
    && ln -sf /usr/share/zoneinfo/Etc/UTC /etc/localtime
RUN useradd --uid 1000 --create-home openiptv && mkdir /data && chown openiptv /data
COPY --from=build /out/iptv-sync-hub /app/iptv-sync-hub
ENV OPENIPTV_DATA=/data OPENIPTV_HUB_PORT=8080
USER openiptv
VOLUME /data
EXPOSE 8080 47810
HEALTHCHECK --interval=30s --timeout=3s CMD bash -c 'exec 3<>/dev/tcp/127.0.0.1/${OPENIPTV_HUB_PORT}'
CMD ["/app/iptv-sync-hub"]
