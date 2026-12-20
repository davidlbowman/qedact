# Presidio's analyzer with a clinical NER model, on top of its published image.
FROM ghcr.io/data-privacy-stack/presidio-analyzer:2.2.366

USER root
# PyTorch's CPU build: the default build brings gigabytes of CUDA. Change the index for a GPU.
RUN pip install --no-cache-dir --index-url https://download.pytorch.org/whl/cpu "torch==2.*" && \
    pip install --no-cache-dir "transformers>=4.51.3,<5.17.0"

ENV NLP_CONF_FILE=/etc/qedact/presidio/nlp.yaml \
    RECOGNIZER_REGISTRY_CONF_FILE=/etc/qedact/presidio/recognizers.yaml \
    HF_HOME=/opt/hf \
    HF_HUB_OFFLINE=1
COPY nlp.yaml recognizers.yaml /etc/qedact/presidio/
# Downloads the models at build time, so the container never reaches the network.
RUN HF_HUB_OFFLINE=0 python install_nlp_models.py --nlp_conf_file "$NLP_CONF_FILE" && \
    HF_HUB_OFFLINE=0 python -c 'from huggingface_hub import snapshot_download as d; d("dslim/bert-base-NER")' && \
    chown -R 1001 /opt/hf
USER 1001
