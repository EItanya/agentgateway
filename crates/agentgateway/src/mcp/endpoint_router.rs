//! PROOF OF CONCEPT: the backend that serves every MCP server of the `mcp:` section.

use crate::http::Request;
use crate::http::route::matches_request;
use crate::types::agent::{Route, RouteBackendReference, RouteMatch};

/// Puts the MCP servers of the top-level `mcp:` section behind one backend, `mcp:router`, as the
/// model router puts the models of the `llm:` section behind `llm:router`. A route on any
/// listener that names the backend serves every server of the section, each under its own path.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointRouter {
	endpoints: Vec<Endpoint>,
}

#[derive(Debug, Clone, serde::Serialize)]
struct Endpoint {
	matches: Vec<RouteMatch>,
	backend: RouteBackendReference,
}

impl EndpointRouter {
	/// Builds the router from the routes the section serves on its own listener, so that both
	/// answer the same paths with the same backends. Policies of those routes stay with them, as
	/// the request policies of the `llm:` section stay with its route.
	pub fn from_routes(routes: &[Route]) -> Self {
		Self {
			endpoints: routes
				.iter()
				.filter_map(|route| {
					Some(Endpoint {
						matches: route.matches.clone(),
						backend: route.backends.first()?.clone(),
					})
				})
				.collect(),
		}
	}

	/// The backend of the MCP server that serves the request's path, if there is one.
	pub fn resolve(&self, req: &Request) -> Option<RouteBackendReference> {
		self
			.endpoints
			.iter()
			.find(|endpoint| endpoint.matches.iter().any(|m| matches_request(m, req)))
			.map(|endpoint| endpoint.backend.clone())
	}
}
