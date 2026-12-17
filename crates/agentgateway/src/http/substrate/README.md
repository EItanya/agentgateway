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

## Destinations served by the gateway (proof of concept)

A route for actor traffic normally has a dynamic backend, and the gateway dials
the authority the actor's policy authorized. A route may instead lead to a
backend the gateway serves in-process: its LLM models or an MCP server. The
route still needs `substrateEgress`, and the actor's policy still has to allow
the request's authority, for example an HTTP rule for `llm.internal` or
`mcp.internal`. An actor whose policy does not allow it gets the usual 403
`actor egress policy denied`.

`substrateEgress` decides which case applies from the route's backend, once,
when it authorizes the request. For a backend the gateway serves, it records no
dial target and requests no client certificate: there is no connection to the
authority to direct or to present one on. The policy's header effects still
apply to the request. From there the gateway handles the request as it would
from any caller, and reaches the model's provider or the MCP server's targets
under its own configuration. Any other non-dynamic backend on an actor route
is refused as before.

Access is by authority only. An actor allowed `llm.internal` may call every
model, and an actor allowed `mcp.internal` may call every MCP server.

### Models

`backend: llm:router` names the model router of the top-level `llm:` section.
Where a model has a key, the gateway's key replaces the one in the actor's
request, as for any caller.

### MCP servers

`backend: mcp:router` names the endpoint router of the top-level `mcp:`
section, which the section defines when it has `gateways` or is `backendOnly`.
It is to the MCP servers what `llm:router` is to the models: one backend that
resolves each request to the backend of one server, here by the request path,
including that server's `/.well-known/...` paths. A path under which no server is served
gets 404, after the route's policies have run.

The backend policies of a server and of the section apply, such as MCP
authentication, MCP authorization and `backendAuth`. Their route policies
stay with the section's own routes, as the request policies of the `llm:`
section stay with its route.

The caller's `Authorization` header reaches the MCP server, so a server can
authenticate the caller itself; `backendAuth` in a target's `policies`
replaces it with a credential the gateway holds.

### Stored entries

With `backendOnly: true` a section serves on no listener of its own, neither
its default port nor a gateway, and only defines its router backend. With
`config.storage.mode: hybrid` the `llm:` and `mcp:` sections can be empty
in the file. A stored `llm.model` joins `llm.models`, and a stored
`mcp.target` whose value has `endpoint: /<name>/mcp` joins the server at that
path, which the router serves as soon as the gateway reloads.

Entries are written through the gateway's REST API, `/api/config/resources`.
The `ui:` section serves it on a named gateway, so the admin server stays on
loopback. The egress config sets `frontendPolicies.connect.mode: tunnel` at
the top level, under which a gateway answers only CONNECT. `frontendPolicies`
on a gateway override the top-level ones for its port, so the gateway that
serves the API sets `connect.mode: deny` and answers plain requests. See
`poc/egress-catalog-example.yaml`.
