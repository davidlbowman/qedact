use telemetry::metrics::{Kind, Metric};

pub static CLICKHOUSE_REQUESTS: Metric = Metric {
    name: "qedact.clickhouse.requests",
    unit: "{request}",
    description: "Requests to the ClickHouse proxy, by outcome and calling app.",
    kind: Kind::Counter,
};
pub static CLICKHOUSE_ROWS: Metric = Metric {
    name: "qedact.clickhouse.rows",
    unit: "{row}",
    description: "Rows forwarded to ClickHouse in INSERTs it accepted.",
    kind: Kind::Counter,
};
pub static CLICKHOUSE_OVERHEAD: Metric = Metric {
    name: "qedact.clickhouse.overhead",
    unit: "s",
    description: "Time qedact adds before an INSERT goes to ClickHouse, column lookups included.",
    kind: Kind::Histogram,
};
