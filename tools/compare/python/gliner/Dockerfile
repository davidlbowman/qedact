FROM python:3.11-slim@sha256:d53230baf257e695b3d3096b8bfe47bb24ebde171eb74b9d3c5164cf017849cf
RUN pip install --no-cache-dir --index-url https://download.pytorch.org/whl/cpu "torch==2.5.1" && \
    pip install --no-cache-dir "gliner==0.2.16" "huggingface_hub<0.27"
RUN python -c 'from huggingface_hub import snapshot_download as fetch; fetch("urchade/gliner_multi_pii-v1", local_dir="/opt/models/gliner_multi_pii-v1")' && \
    python -c 'import json; config = json.load(open("/opt/models/gliner_multi_pii-v1/gliner_config.json")); print(config["model_name"])' > /opt/models/encoder_name && \
    python -c 'from huggingface_hub import snapshot_download as fetch; name = open("/opt/models/encoder_name").read().strip(); fetch(name)'
ENV HF_HUB_OFFLINE=1 TRANSFORMERS_OFFLINE=1
