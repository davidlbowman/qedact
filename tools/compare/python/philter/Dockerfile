FROM python:3.10-slim@sha256:6ff506466f8b1e981719b468cc0023b8ef000b983cdec0eafe119d01f379e31d
RUN pip install --no-cache-dir "philter-ucsf==1.0.3" "nltk==3.9.1" "chardet==5.2.0" "numpy==1.26.4" "pandas==2.2.3" "xmltodict==0.14.2" && \
    python -c 'import nltk; [nltk.download(name, quiet=True, raise_on_error=True) for name in ("punkt", "punkt_tab", "averaged_perceptron_tagger", "averaged_perceptron_tagger_eng")]'
