use crate::{Format, Route};

fn is_written_path(path: &str) -> bool {
    path.starts_with('.') && path.split('.').skip(1).all(|name| !name.is_empty() && !name.starts_with('[') && !name.contains('*'))
}

impl Format {
    fn paths(&self) -> Vec<(&'static str, &'static str)> {
        let request = &self.request;
        let stream = &self.reply.stream;
        let attachments = &request.attachments;
        let lists = [
            ("exempt_paths", request.exempt_paths),
            ("identifier_paths", request.identifier_paths),
            ("media_paths", attachments.media_paths),
            ("payload_paths", attachments.payload_paths),
            ("fragment_paths", stream.fragment_paths),
            ("whole_paths", stream.whole_paths),
            ("repeated_paths", stream.repeated_paths),
        ];
        let mut paths = Vec::new();
        for (list, entries) in lists {
            paths.extend(entries.iter().map(|&path| (list, path)));
        }
        paths.extend(attachments.part_lists.iter().map(|parts| ("part_lists", parts.path)));
        paths.extend(request.item_labels.iter().map(|label| ("item_labels", label.path)));
        paths.extend(stream.fragment_ends.iter().map(|end| ("fragment_ends", end.path)));
        paths
    }

    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.scanned_routes.is_empty() {
            problems.push("scanned_routes is empty, so nothing would be served".to_string());
        }
        let routes = || self.scanned_routes.iter().chain(self.passed_routes);
        for route in routes().filter(|route| !starts_with_slashes(route)) {
            problems.push(format!("the route to {:?} needs paths, and each has to start with /", route.upstream_path));
        }
        for (list, path) in self.paths().into_iter().filter(|(_, path)| !is_written_path(path)) {
            problems.push(format!("{list} has {path:?}, but a path is written as .member.list[].member"));
        }
        let exempt = self.request.exempt_paths;
        for path in self.request.attachments.payload_paths.iter().filter(|path| exempt.contains(path)) {
            problems.push(format!("{path} is in exempt_paths and in payload_paths, so an attachment there could go unnoticed"));
        }
        for path in self.request.identifier_paths.iter().filter(|path| exempt.contains(path)) {
            problems.push(format!("{path} is in exempt_paths and in identifier_paths, but an exempt text gets no stand-in"));
        }
        problems
    }
}

fn starts_with_slashes(route: &Route) -> bool {
    !route.paths.is_empty() && route.paths.iter().chain([&route.upstream_path]).all(|path| path.starts_with('/'))
}
