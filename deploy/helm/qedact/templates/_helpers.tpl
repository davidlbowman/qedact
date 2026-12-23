{{- define "qedact.name" -}}
{{- .Chart.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "qedact.fullname" -}}
{{- if contains .Chart.Name .Release.Name -}}
{{- .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-%s" .Release.Name .Chart.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}

{{- define "qedact.selectorLabels" -}}
app.kubernetes.io/name: {{ include "qedact.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "qedact.labels" -}}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" }}
{{ include "qedact.selectorLabels" . }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/component: {{ .Values.role }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
{{- end -}}

{{- define "qedact.serviceAccountName" -}}
{{- if .Values.serviceAccount.create -}}
{{- default (include "qedact.fullname" .) .Values.serviceAccount.name -}}
{{- else -}}
{{- default "default" .Values.serviceAccount.name -}}
{{- end -}}
{{- end -}}

{{- define "qedact.image" -}}
{{- printf "%s:%s" .Values.image.repository (default .Chart.AppVersion .Values.image.tag) -}}
{{- end -}}

{{- define "qedact.isSidecar" -}}
{{- if eq .Values.role "sidecar" -}}true{{- end -}}
{{- end -}}

{{- define "qedact.listenHost" -}}
{{- if include "qedact.isSidecar" . -}}127.0.0.1{{- else -}}0.0.0.0{{- end -}}
{{- end -}}

{{- define "qedact.policyConfigMapName" -}}
{{- if .Values.policy.existingConfigMap -}}
{{- .Values.policy.existingConfigMap -}}
{{- else if .Values.policy.content -}}
{{- printf "%s-policy" (include "qedact.fullname" .) -}}
{{- end -}}
{{- end -}}

{{- define "qedact.diskQueueIsPersistent" -}}
{{- if and (eq .Values.queue.type "disk") .Values.queue.disk.persistent (not (include "qedact.isSidecar" .)) -}}true{{- end -}}
{{- end -}}

{{- define "qedact.checkInputs" -}}
{{- $inputs := .Values.inputs -}}
{{- if not (or $inputs.telemetry.enabled $inputs.prompts.enabled $inputs.json.enabled $inputs.clickhouse.enabled) -}}
{{- fail "turn on at least one of inputs.telemetry, inputs.prompts, inputs.json and inputs.clickhouse" -}}
{{- end -}}
{{- if and $inputs.telemetry.enabled (not .Values.upstream.endpoint) -}}
{{- fail "inputs.telemetry needs upstream.endpoint" -}}
{{- end -}}
{{- if and $inputs.clickhouse.enabled (not $inputs.clickhouse.upstream) -}}
{{- fail "inputs.clickhouse needs inputs.clickhouse.upstream" -}}
{{- end -}}
{{- if and (include "qedact.isSidecar" .) (not $inputs.telemetry.enabled) -}}
{{- fail "role sidecar needs inputs.telemetry" -}}
{{- end -}}
{{- end -}}

{{- define "qedact.fromSecret" -}}
- name: {{ .name }}
  valueFrom:
    secretKeyRef:
      name: {{ .secret }}
      key: {{ .key }}
{{- end -}}

{{- define "qedact.listen" -}}
- name: {{ .name }}
  value: {{ printf "%s:%v" (include "qedact.listenHost" .root) .port | quote }}
{{- end -}}

{{- define "qedact.inputEnvironment" -}}
{{- $inputs := .Values.inputs -}}
{{- with $inputs.prompts }}{{ if .enabled }}
{{ include "qedact.listen" (dict "root" $ "name" "QEDACT_PROMPT_LISTEN" "port" .port) }}
- name: QEDACT_PROMPT_FORMAT
  value: {{ .format | quote }}
- name: QEDACT_PROMPT_UPSTREAM
  value: {{ .upstream | quote }}
{{- if .keySecret }}
{{ include "qedact.fromSecret" (dict "name" "QEDACT_PROMPT_KEY" "secret" .keySecret "key" "key") }}
{{- end }}
{{- with .env }}
{{ toYaml . }}
{{- end }}
{{- end }}{{ end }}
{{- with $inputs.json }}{{ if .enabled }}
{{ include "qedact.listen" (dict "root" $ "name" "QEDACT_JSON_LISTEN" "port" .port) }}
{{- if .tokenSecret }}
{{ include "qedact.fromSecret" (dict "name" "QEDACT_JSON_TOKEN" "secret" .tokenSecret "key" "token") }}
{{- end }}
{{- if .keySecret }}
{{ include "qedact.fromSecret" (dict "name" "QEDACT_JSON_KEY" "secret" .keySecret "key" "key") }}
{{- end }}
{{- with .env }}
{{ toYaml . }}
{{- end }}
{{- end }}{{ end }}
{{- with $inputs.clickhouse }}{{ if .enabled }}
{{ include "qedact.listen" (dict "root" $ "name" "QEDACT_CLICKHOUSE_LISTEN" "port" .port) }}
- name: QEDACT_CLICKHOUSE_UPSTREAM
  value: {{ .upstream | quote }}
- name: QEDACT_CLICKHOUSE_TYPED_COLUMNS
  value: {{ .typedColumns | quote }}
{{- if .keepColumns }}
- name: QEDACT_CLICKHOUSE_KEEP_COLUMNS
  value: {{ .keepColumns | quote }}
{{- end }}
{{- if .keySecret }}
{{ include "qedact.fromSecret" (dict "name" "QEDACT_CLICKHOUSE_KEY" "secret" .keySecret "key" "key") }}
{{- end }}
{{- with .env }}
{{ toYaml . }}
{{- end }}
{{- end }}{{ end }}
{{- end -}}

{{- define "qedact.ports" -}}
{{- $inputs := .Values.inputs -}}
{{- $ports := list -}}
{{- if $inputs.telemetry.enabled -}}
{{- $ports = append $ports (dict "name" "otlp-grpc" "port" .Values.ports.grpc "protocol" "grpc") -}}
{{- $ports = append $ports (dict "name" "otlp-http" "port" .Values.ports.http "protocol" "http") -}}
{{- end -}}
{{- range $name := list "prompts" "json" "clickhouse" -}}
{{- $input := get $inputs $name -}}
{{- if $input.enabled -}}
{{- $ports = append $ports (dict "name" $name "port" $input.port "protocol" "http") -}}
{{- end -}}
{{- end -}}
{{- dict "list" $ports | toJson -}}
{{- end -}}

{{- define "qedact.upstreamPort" -}}
{{- $url := urlParse . -}}
{{- $port := regexFind ":[0-9]+$" $url.host | trimPrefix ":" -}}
{{- if $port -}}{{ $port }}{{- else if eq $url.scheme "https" -}}443{{- else -}}80{{- end -}}
{{- end -}}

{{- define "qedact.egressPorts" -}}
{{- $ports := list -}}
{{- range .Values.networkPolicy.upstreamPorts -}}{{- $ports = append $ports (int .) -}}{{- end -}}
{{- with .Values.inputs.prompts -}}{{- if .enabled -}}{{- $ports = append $ports (include "qedact.upstreamPort" .upstream | int) -}}{{- end -}}{{- end -}}
{{- with .Values.inputs.clickhouse -}}{{- if .enabled -}}{{- $ports = append $ports (include "qedact.upstreamPort" .upstream | int) -}}{{- end -}}{{- end -}}
{{- $ports | uniq | toJson -}}
{{- end -}}

{{- define "qedact.environment" -}}
{{- include "qedact.checkInputs" . -}}
{{- if .Values.upstream.endpoint -}}
- name: QEDACT_UPSTREAM
  value: {{ .Values.upstream.endpoint | quote }}
{{ end -}}
- name: QEDACT_MODE
  value: {{ .Values.mode | quote }}
{{- if .Values.inputs.telemetry.enabled }}
{{ include "qedact.listen" (dict "root" . "name" "QEDACT_LISTEN" "port" .Values.ports.http) }}
{{ include "qedact.listen" (dict "root" . "name" "QEDACT_GRPC_LISTEN" "port" .Values.ports.grpc) }}
{{- else }}
- name: QEDACT_LISTEN
  value: "off"
- name: QEDACT_GRPC_LISTEN
  value: "off"
{{- end }}
{{- with include "qedact.inputEnvironment" . | trim }}
{{ . }}
{{- end }}
- name: QEDACT_HEALTH_LISTEN
  value: {{ printf "0.0.0.0:%v" .Values.ports.health | quote }}
- name: QEDACT_MODELS
  value: {{ .Values.models.path | quote }}
{{- if include "qedact.policyConfigMapName" . }}
- name: QEDACT_POLICY
  value: /etc/qedact/policy/qedact.toml
{{- end }}
{{- if .Values.policy.codeowners }}
- name: QEDACT_CODEOWNERS
  value: /etc/qedact/owners/CODEOWNERS
{{- end }}
- name: QEDACT_POLICY_RELOAD
  value: {{ .Values.policy.reloadSeconds | quote }}
{{- if eq .Values.queue.type "off" }}
- name: QEDACT_QUEUE
  value: "off"
{{- else }}
- name: QEDACT_QUEUE
  value: {{ .Values.queue.type | quote }}
- name: QEDACT_QUEUE_DIR
  value: /var/lib/qedact/queue
- name: QEDACT_QUEUE_SIZE
  value: {{ .Values.queue.requests | quote }}
- name: QEDACT_QUEUE_MAX_MIB
  value: {{ .Values.queue.maxMiB | quote }}
- name: QEDACT_QUEUE_CONSUMERS
  value: {{ .Values.queue.consumers | quote }}
- name: QEDACT_RETRY_INITIAL
  value: {{ .Values.queue.retry.initialSeconds | quote }}
- name: QEDACT_RETRY_MAX_INTERVAL
  value: {{ .Values.queue.retry.maxIntervalSeconds | quote }}
- name: QEDACT_RETRY_MAX_ELAPSED
  value: {{ .Values.queue.retry.maxElapsedSeconds | quote }}
{{- end }}
{{- if .Values.tls.secretName }}
- name: QEDACT_TLS_CERT
  value: /etc/qedact/tls/tls.crt
- name: QEDACT_TLS_KEY
  value: /etc/qedact/tls/tls.key
{{- end }}
{{- if .Values.upstream.caConfigMap }}
- name: QEDACT_CA_FILE
  value: /etc/qedact/upstream-ca/ca.crt
{{- end }}
{{- if .Values.upstream.clientCertificateSecret }}
- name: QEDACT_UPSTREAM_CERT
  value: /etc/qedact/upstream-client/tls.crt
- name: QEDACT_UPSTREAM_KEY
  value: /etc/qedact/upstream-client/tls.key
{{- end }}
{{- if .Values.upstream.headersSecret }}
- name: QEDACT_UPSTREAM_HEADERS
  valueFrom:
    secretKeyRef:
      name: {{ .Values.upstream.headersSecret }}
      key: headers
{{- end }}
- name: QEDACT_TIMEOUT
  value: {{ .Values.upstream.timeoutSeconds | quote }}
- name: QEDACT_CACHE
  value: {{ .Values.detection.cacheTexts | quote }}
- name: QEDACT_MAX_BODY_MIB
  value: {{ .Values.detection.maxBodyMiB | quote }}
- name: QEDACT_THREADS
  value: {{ .Values.detection.httpThreads | quote }}
- name: QEDACT_GRPC_CONNECTIONS
  value: {{ .Values.detection.grpcConnections | quote }}
- name: QEDACT_METRICS_INTERVAL
  value: {{ .Values.metrics.pushIntervalSeconds | quote }}
- name: QEDACT_SHUTDOWN_TIMEOUT
  value: {{ .Values.shutdownTimeoutSeconds | quote }}
{{- with .Values.extraEnv }}
{{ toYaml . }}
{{- end }}
{{- end -}}

{{- define "qedact.volumeMounts" -}}
{{- if include "qedact.policyConfigMapName" . }}
- name: policy
  mountPath: /etc/qedact/policy
  readOnly: true
{{- end }}
{{- if .Values.policy.codeowners }}
- name: codeowners
  mountPath: /etc/qedact/owners
  readOnly: true
{{- end }}
{{- if ne .Values.models.source "image" }}
- name: models
  mountPath: {{ .Values.models.path }}
  readOnly: true
{{- end }}
{{- if eq .Values.queue.type "disk" }}
- name: queue
  mountPath: /var/lib/qedact/queue
{{- end }}
{{- if .Values.tls.secretName }}
- name: tls
  mountPath: /etc/qedact/tls
  readOnly: true
{{- end }}
{{- if .Values.upstream.caConfigMap }}
- name: upstream-ca
  mountPath: /etc/qedact/upstream-ca
  readOnly: true
{{- end }}
{{- if .Values.upstream.clientCertificateSecret }}
- name: upstream-client
  mountPath: /etc/qedact/upstream-client
  readOnly: true
{{- end }}
{{- end -}}

{{- define "qedact.container" -}}
- name: qedact
  {{- if include "qedact.isSidecar" . }}
  restartPolicy: Always
  {{- end }}
  image: {{ include "qedact.image" . }}
  imagePullPolicy: {{ .Values.image.pullPolicy }}
  env:
{{ include "qedact.environment" . | indent 4 }}
  ports:
    {{- if not (include "qedact.isSidecar" .) }}
    {{- range (include "qedact.ports" . | fromJson).list }}
    - name: {{ .name }}
      containerPort: {{ .port }}
      protocol: TCP
    {{- end }}
    {{- end }}
    - name: health
      containerPort: {{ .Values.ports.health }}
      protocol: TCP
  startupProbe:
    httpGet:
      path: /readyz
      port: health
    periodSeconds: {{ .Values.startupProbe.periodSeconds }}
    failureThreshold: {{ .Values.startupProbe.failureThreshold }}
  livenessProbe:
    httpGet:
      path: /healthz
      port: health
    periodSeconds: 10
  readinessProbe:
    httpGet:
      path: /readyz
      port: health
    periodSeconds: 5
  resources:
{{ toYaml .Values.resources | indent 4 }}
  securityContext:
{{ toYaml .Values.securityContext | indent 4 }}
  {{- $mounts := include "qedact.volumeMounts" . | trim }}
  {{- if $mounts }}
  volumeMounts:
{{ $mounts | trim | indent 4 }}
  {{- end }}
{{- end -}}

{{- define "qedact.modelsInitContainer" -}}
{{- if eq .Values.models.source "initContainer" }}
- name: models
  image: {{ required "models.initContainer.image is required when models.source is initContainer" .Values.models.initContainer.image }}
  imagePullPolicy: {{ .Values.image.pullPolicy }}
  command: ["sh", "-c", {{ printf "cp -R %s/. /target/" .Values.models.initContainer.sourcePath | quote }}]
  securityContext:
{{ toYaml .Values.securityContext | indent 4 }}
  volumeMounts:
    - name: models
      mountPath: /target
{{- end }}
{{- end -}}

{{- define "qedact.volumes" -}}
{{- if include "qedact.policyConfigMapName" . }}
- name: policy
  configMap:
    name: {{ include "qedact.policyConfigMapName" . }}
{{- end }}
{{- if .Values.policy.codeowners }}
- name: codeowners
  configMap:
    name: {{ printf "%s-codeowners" (include "qedact.fullname" .) }}
{{- end }}
{{- if eq .Values.models.source "persistentVolumeClaim" }}
- name: models
  persistentVolumeClaim:
    claimName: {{ required "models.persistentVolumeClaim.claimName is required when models.source is persistentVolumeClaim" .Values.models.persistentVolumeClaim.claimName }}
    readOnly: true
{{- else if eq .Values.models.source "initContainer" }}
- name: models
  emptyDir:
    sizeLimit: {{ .Values.models.initContainer.sizeLimit }}
{{- end }}
{{- if and (eq .Values.queue.type "disk") (not (include "qedact.diskQueueIsPersistent" .)) }}
- name: queue
  emptyDir:
    sizeLimit: {{ .Values.queue.disk.sizeLimit }}
{{- end }}
{{- if .Values.tls.secretName }}
- name: tls
  secret:
    secretName: {{ .Values.tls.secretName }}
{{- end }}
{{- if .Values.upstream.caConfigMap }}
- name: upstream-ca
  configMap:
    name: {{ .Values.upstream.caConfigMap }}
{{- end }}
{{- if .Values.upstream.clientCertificateSecret }}
- name: upstream-client
  secret:
    secretName: {{ .Values.upstream.clientCertificateSecret }}
{{- end }}
{{- end -}}

{{- define "qedact.podMetadata" -}}
labels:
{{ include "qedact.selectorLabels" . | indent 2 }}
{{- with .Values.podLabels }}
{{ toYaml . | indent 2 }}
{{- end }}
{{- if or .Values.metrics.scrapeAnnotations .Values.podAnnotations }}
annotations:
  {{- if .Values.metrics.scrapeAnnotations }}
  prometheus.io/scrape: "true"
  prometheus.io/port: {{ .Values.ports.health | quote }}
  prometheus.io/path: /metrics
  {{- end }}
  {{- with .Values.podAnnotations }}
{{ toYaml . | indent 2 }}
  {{- end }}
{{- end }}
{{- end -}}

{{- define "qedact.podSpec" -}}
serviceAccountName: {{ include "qedact.serviceAccountName" .root }}
automountServiceAccountToken: false
terminationGracePeriodSeconds: {{ add .root.Values.shutdownTimeoutSeconds 5 }}
securityContext:
{{ toYaml .root.Values.podSecurityContext | indent 2 }}
{{- with .root.Values.imagePullSecrets }}
imagePullSecrets:
{{ toYaml . | indent 2 }}
{{- end }}
{{- $models := include "qedact.modelsInitContainer" .root | trim }}
{{- if or $models (include "qedact.isSidecar" .root) }}
initContainers:
{{- if $models }}
{{ $models | indent 2 }}
{{- end }}
{{- if include "qedact.isSidecar" .root }}
{{ include "qedact.container" .root | indent 2 }}
{{- end }}
{{- end }}
containers:
{{- if include "qedact.isSidecar" .root }}
{{ .appContainers }}
{{- else }}
{{ include "qedact.container" .root | indent 2 }}
{{- end }}
{{- $volumes := include "qedact.volumes" .root | trim }}
{{- if $volumes }}
volumes:
{{ $volumes | trim | indent 2 }}
{{- end }}
{{- with .root.Values.nodeSelector }}
nodeSelector:
{{ toYaml . | indent 2 }}
{{- end }}
{{- with .root.Values.tolerations }}
tolerations:
{{ toYaml . | indent 2 }}
{{- end }}
{{- if .root.Values.affinity }}
affinity:
{{ toYaml .root.Values.affinity | indent 2 }}
{{- else if not (include "qedact.isSidecar" .root) }}
affinity:
  podAntiAffinity:
    preferredDuringSchedulingIgnoredDuringExecution:
      - weight: 100
        podAffinityTerm:
          topologyKey: kubernetes.io/hostname
          labelSelector:
            matchLabels:
{{ include "qedact.selectorLabels" .root | indent 14 }}
{{- end }}
{{- with .root.Values.topologySpreadConstraints }}
topologySpreadConstraints:
{{ toYaml . | indent 2 }}
{{- end }}
{{- end -}}
