# qedact, and the demo's generator and leakcheck, in one image. The binaries are static, built
# by Rattle on the host (scripts/build.sh), since building the compiler takes hours: the image
# only holds them.
FROM scratch
COPY dist/qedact dist/generator dist/leakcheck /usr/bin/
COPY qedact/qedact.toml /etc/qedact/qedact.toml
USER 65534
ENTRYPOINT ["/usr/bin/qedact"]
