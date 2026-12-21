# qedact, and the demo's generator and leakcheck, in one image. The binaries are static, built
# by Rattle on the host (scripts/build.sh), since building the compiler takes hours: the image
# only holds them.
FROM scratch
COPY dist/qedact dist/generator dist/leakcheck /usr/bin/
COPY qedact/qedact.toml /etc/qedact/qedact.toml
# The roots an https upstream is checked against; scripts/build.sh copies the host's.
COPY dist/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
# OTLP/gRPC, OTLP/HTTP, and the plain health port the healthcheck asks, on loopback.
EXPOSE 4317 4318
USER 65534
ENTRYPOINT ["/usr/bin/qedact"]
