from gliner import GLiNER

from common import run

MODEL_PATH = "/opt/models/gliner_multi_pii-v1"
THRESHOLD = 0.5
LABELS = {
    "person": "PERSON",
    "email": "EMAIL_ADDRESS",
    "phone number": "PHONE_NUMBER",
    "address": "LOCATION",
    "date of birth": "DATE_TIME",
    "date": "DATE_TIME",
    "social security number": "US_SSN",
    "credit card number": "CREDIT_CARD",
    "medical record number": "MEDICAL_RECORD_NUMBER",
    "health insurance id number": "US_HEALTH_INSURANCE_MEMBER_ID",
    "ip address": "IP_ADDRESS",
    "username": "USERNAME",
    "postal code": "US_ZIP_CODE",
    "driver's license number": "US_DRIVER_LICENSE",
    "passport number": "US_PASSPORT",
}


def main():
    model = GLiNER.from_pretrained(MODEL_PATH, local_files_only=True)
    labels = list(LABELS)

    def detect(text):
        found = model.predict_entities(text, labels, threshold=THRESHOLD)
        return [(entity["start"], entity["end"], LABELS[entity["label"]], entity["score"]) for entity in found]

    run("gliner-multi-pii", detect)


if __name__ == "__main__":
    main()
