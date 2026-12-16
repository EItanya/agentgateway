# Substrate actor egress

The egress policies use the protocol-based API from
[Substrate PR #1751](https://github.com/agent-substrate/substrate/pull/1751).

Configure `substrateEgressActorResolution` on the CONNECT frontend. Its control
API backend handles both `GetActor` (before returning 200 to CONNECT) and
`GetActorEgressPolicy` (when the inner TLS ClientHello arrives). Actor traffic is
classified from its first bytes, independently of the destination port.

Set `protocol: AUTO` on the internal destination bind and supply these protocol
handlers:

- An HTTP listener and HTTP route for cleartext requests.
- An HTTPS listener with `dynamicCa` TLS configuration and an HTTP route for
  intercepted HTTPS. Actors must trust that CA.
- A TLS listener without termination and a TCP route for passthrough.

These listeners can cover the same names. The actor's policy chooses HTTPS
interception or TLS passthrough before listener selection. An unmatched name or
port selects interception so the gateway can return 403 before routing or auth
policies run. This completes TLS with the actor without contacting an upstream;
an allowed HTTP authority cannot override that connection's denial. Missing or
invalid SNI, unsupported protocols, and failed policy lookups close the connection.
No matching handler also closes
the connection. Server-first connections time out during protocol detection.
Cleartext detection uses the gateway's existing standard HTTP method list and
HTTP/2 prior-knowledge preface; custom method tokens are not recognized.

Every HTTP route serving actor traffic must select a `substrateEgress` request
policy. It fetches the current policy on each request, checks the authority
against the HTTP or HTTPS rules for the inner transport, and applies only the
winning rule's effects. For HTTPS, the ClientHello SNI selects the certificate;
the request authority is authorized independently. Upgrades in Substrate are
denied (including CONNECT).

Egress authorization failures return HTTP 403 with the body
`actor egress policy denied`. Detailed failure reasons remain in gateway logs.

WebSocket upgrades return HTTP 403 with the exact body
`WebSocket egress is not supported` (no trailing newline), for both HTTP and
intercepted HTTPS. This denial runs even on a rejection route without a
`substrateEgress` policy, before credential effects or upstream dialing.
Actor-originated CONNECT requests inside that tunnel likewise return HTTP 403
with the exact body `CONNECT egress is not supported`, before request policy
evaluation, regardless of the listener's CONNECT mode. The authenticated outer
CONNECT remains supported.

Configure an access-log field
`substrate.connect.authority: 'destination.address + ":" + string(destination.port)'` to record the
original CONNECT destination alongside `ate.actor.name`, `ate.atespace`, and
`http.status`. For Substrate's numeric CONNECT targets, these destination fields
come from the outer CONNECT URI and survive tunnel re-entry and TLS interception.
Do not read the target from `source.connectHeaders`: HTTP/2 carries it in
`:authority`, not a Host header.
A successful outer CONNECT is not evidence of an inner HTTP
request's success; intercepted HTTPS must emit its own HTTP access record.

When ingress exhausts its parking budget because no worker can fit the actor,
it returns HTTP 503 with the body `no worker has room for the actor`.

Both HTTP and TLS passthrough routes require dynamic backends. The gateway
resolves the authorized HTTP authority or TLS SNI through DNS and uses the
original CONNECT destination port. The CONNECT IP, an authority port, and a
configured dynamic target expression cannot override that destination.
Intercepted HTTPS defaults to TLS on dynamic upstream connections; `backendTLS`
can configure private roots or client certificates. Passthrough TCP routes use
the SNI and original destination port, with no backend TLS termination or
credential effects. Their policy decision lasts for the connection.
New connections use the current policy. When testing revocation of passthrough,
keep the hostname in an HTTP rule so Substrate's DNS relay still resolves it;
otherwise DNS can refuse the lookup before the gateway sees a connection.

Exact names rank ahead of single-label wildcards, then `*`; explicit ports rank
ahead of all ports. Omitted HTTP/HTTPS ports default to 80/443. Passthrough requires
ports. `replace_headers` resolves credentials only for headers already present
in the actor's request, replacing any placeholder value.

## Models served by the gateway (proof of concept)

One exception to the dynamic-backend rule: an HTTP route for actor traffic may
name a model router backend, the `llm:router` backend that the top-level `llm:`
section creates. The route still needs `substrateEgress`, and the actor's
policy still has to allow the request's authority, for example an HTTP rule for
`llm.internal`. The gateway then answers from a provider configured under
`llm.models` and does not dial the authority. Any other non-dynamic backend on
an actor route, except an MCP backend (see below), is refused as before. See
`poc/egress-catalog-example.yaml`.

Per-actor model access is not enforced here. An actor whose policy allows the
route's authority may call every model in `llm.models`, and the model list
(`/v1/models`) holds all of them. An actor whose policy does not allow the
authority gets the usual 403 `actor egress policy denied`.

The gateway removes `Authorization`, `x-api-key`, `api-key` and
`x-goog-api-key` from the actor's request, and drops a client certificate the
policy selected, before it applies the provider's own credential.

## MCP servers served by the gateway (proof of concept)

The second exception: an HTTP route for actor traffic may lead to an MCP
backend. The gateway then serves the MCP server itself and dials the backend's
targets, not the authority the actor called.

`backend: mcp:router` on a route delegates to the route group of that name,
which the top-level `mcp:` section generates when it has `gateways`. The group
holds the section's own route for each MCP server that has at least one
target: one per `mcp.endpoints` entry, or the `/mcp` server when the section
has only top-level `targets`. A request goes to the server whose path its own
path starts with, including that server's `/.well-known/...` paths. Because
these are the section's routes, a server's `policies` and the section's shared
`policies` apply as they do on the section's gateway. A path under which no
server is served gets 404 with a JSON body whose `error.code` is
`mcp_server_not_found`. `routeGroup: mcp:router` is the same reference.

The delegating route still needs `substrateEgress`, and the actor's policy
still has to allow the request's authority, for example an HTTP rule for
`mcp.internal`. Per-actor server access is not enforced here: an actor whose
policy allows the authority may call every server in the group. An actor whose
policy does not allow it gets 403 `actor egress policy denied`, whether or not
the path names a server.

Before the MCP backend handles an actor's request, the gateway drops the dial
override to the authorized authority and a client certificate the policy
selected. Each call to a target would otherwise carry them. The caller's
`Authorization` header is kept, so a server can authenticate the caller
itself; `backendAuth` in a target's `policies` replaces it with a credential
the gateway holds.

With `config.storage.mode: hybrid` the `llm:` and `mcp:` sections can be empty
in the file. A stored `llm.model` joins `llm.models`, and a stored
`mcp.target` whose value has `endpoint: /<name>/mcp` joins the server at that
path, which `mcp:router` serves as soon as the gateway reloads. Removing a
server's last target removes it from the group. See
`poc/egress-catalog-example.yaml`.
