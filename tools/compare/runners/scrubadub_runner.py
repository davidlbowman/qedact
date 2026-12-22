import scrubadub
import scrubadub_spacy

from common import run

ENTITIES = {
    "address": "LOCATION",
    "credit_card": "CREDIT_CARD",
    "date_of_birth": "DATE_TIME",
    "email": "EMAIL_ADDRESS",
    "name": "PERSON",
    "phone": "PHONE_NUMBER",
    "postalcode": "US_ZIP_CODE",
    "social_security_number": "US_SSN",
    "url": "URL",
    "drivers_licence": "US_DRIVER_LICENSE",
    "tax_reference_number": "US_ITIN",
    "vehicle_licence_plate": "LICENSE_PLATE",
    "organization": "ORGANIZATION",
    "location": "LOCATION",
}


def build_scrubber():
    scrubber = scrubadub.Scrubber(locale="en_US")
    scrubber.add_detector(scrubadub_spacy.detectors.SpacyEntityDetector(model="en_core_web_lg"))
    return scrubber


def main():
    scrubber = build_scrubber()

    def detect(text):
        return [(filth.beg, filth.end, ENTITIES.get(filth.type, filth.type.upper()), 1.0) for filth in scrubber.iter_filth(text)]

    run("scrubadub", detect)


if __name__ == "__main__":
    main()
