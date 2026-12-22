FROM ghcr.io/data-privacy-stack/presidio-analyzer:2.2.366@sha256:036d2f9b3c274fb36497383acef8f2d5aea528a014801c2c3040fb067990c79c

USER root
RUN pip install --no-cache-dir --index-url https://download.pytorch.org/whl/cpu "torch==2.16.0" && \
    pip install --no-cache-dir "transformers==5.16.1" "huggingface_hub==1.33.0" && \
    pip install --no-cache-dir "https://github.com/explosion/spacy-models/releases/download/en_core_web_sm-3.8.0/en_core_web_sm-3.8.0-py3-none-any.whl"
RUN python -c 'from huggingface_hub import snapshot_download as fetch; fetch("StanfordAIMI/stanford-deidentifier-base", revision="661b9c1c717d3165512d440abc3700c386aefab6", local_dir="/opt/models/stanford-deidentifier-base"); fetch("dslim/bert-base-NER", revision="d1a3e8f13f8c3566299d95fcfc9a8d2382a9affc", local_dir="/opt/models/dslim-bert-base-ner", allow_patterns=["*.json", "*.txt", "*.safetensors"])' && \
    chmod -R a+rX /opt/models
COPY nlp.yaml recognizers.yaml /etc/qedact-compare/presidio/
ENV HF_HUB_OFFLINE=1 TRANSFORMERS_OFFLINE=1
USER 1001
