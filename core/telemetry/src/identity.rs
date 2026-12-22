use otlp::build::{Attributes, Resource, Scope};

pub const SERVICE_NAME: &str = "qedact";

pub fn resource(instance: &str) -> Resource {
    let mut resource = Resource::new();
    resource
        .string_attribute("service.name", SERVICE_NAME)
        .string_attribute("service.version", env!("QEDACT_VERSION"))
        .string_attribute("service.instance.id", instance);
    resource
}

pub fn scope() -> Scope {
    Scope::named(SERVICE_NAME, env!("QEDACT_VERSION"))
}
