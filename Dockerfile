FROM scratch
COPY dist/qedact dist/generator dist/leakcheck /usr/bin/
COPY qedact/qedact.toml /etc/qedact/qedact.toml
COPY dist/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
EXPOSE 4317 4318
USER 65534
ENTRYPOINT ["/usr/bin/qedact"]
