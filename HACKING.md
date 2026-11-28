Enter the development shell with `nix develop`.

Open the code in your editor.

Run `just dev` to serve the same UI over TCP on IPv6 loopback
(`http://[::1]:2345/`) and over the Unix socket at `dev/2345/http.sock`.
From the repository root, use the same URL to reach the UI over the socket:

```sh
curl --unix-socket dev/2345/http.sock 'http://[::1]:2345/'
```

Both listeners stay bound during hot reload. Each port gets its own socket
and data directory. For example, run `just dev 3000` in another terminal to
start a separate instance on port 3000 with socket `dev/3000/http.sock`.

For agent-driven UI interaction, use `just dev-no-open` and the project
`preview-rostra` skill.
