FROM scratch
ARG VERSION=0.6.0
LABEL org.opencontainers.image.title="qedact" \
      org.opencontainers.image.description="Finds, redacts and reports PHI and PII in telemetry, AI prompts, JSON and ClickHouse INSERTs" \
      org.opencontainers.image.source="https://github.com/davidlbowman/qedact" \
      org.opencontainers.image.version="${VERSION}"
COPY dist/qedact dist/generator dist/leakcheck dist/mock-llm dist/playground dist/promptcheck dist/promptload /usr/bin/
COPY LICENSE NOTICE dist/THIRD_PARTY_LICENSES /licenses/
COPY apps/qedact/qedact.toml /etc/qedact/qedact.toml
COPY dist/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --chown=65534:65534 --chmod=0700 dist/state/ /var/lib/qedact/
ENV QEDACT_QUEUE_DIR=/var/lib/qedact/queue
EXPOSE 4317 4318 8790 8792 8124
USER 65534:65534
ENTRYPOINT ["/usr/bin/qedact"]
