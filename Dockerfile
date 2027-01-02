# syntax=docker/dockerfile:1

# ---- Stage 1: build the server binary and the client WASM package ----
# The Rust of rust-toolchain.toml (check.sh makes sure they agree).
FROM rust:1.100.1-slim-trixie@sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e AS build

# The checksums are those of this version's release: change them with it
# (sha256sum of wasm-pack-v<version>-<arch>-unknown-linux-musl.tar.gz).
ARG WASM_PACK_VERSION=0.15.1
ARG WASM_PACK_SHA256_x86_64=410101009739b9d01c7d5affaaad6e9c9a24b4cba6791a4805db8e89b9bf7af2
ARG WASM_PACK_SHA256_aarch64=7004853c7925ae1984033b5f25866ec604bbc921ef956d5e6c5595bc5af6d30c
RUN apt-get update \
 && apt-get install -y --no-install-recommends curl ca-certificates brotli \
 && rm -rf /var/lib/apt/lists/* \
 && rustup target add wasm32-unknown-unknown \
 && case "$(uname -m)" in \
      x86_64) sum="$WASM_PACK_SHA256_x86_64" ;; \
      aarch64) sum="$WASM_PACK_SHA256_aarch64" ;; \
      *) echo "no wasm-pack checksum for $(uname -m)" >&2; exit 1 ;; \
    esac \
 && curl -sSfL -o /tmp/wasm-pack.tar.gz "https://github.com/wasm-bindgen/wasm-pack/releases/download/v${WASM_PACK_VERSION}/wasm-pack-v${WASM_PACK_VERSION}-$(uname -m)-unknown-linux-musl.tar.gz" \
 && echo "$sum  /tmp/wasm-pack.tar.gz" | sha256sum -c - \
 && tar xzf /tmp/wasm-pack.tar.gz --strip-components=1 -C /usr/local/bin --wildcards '*/wasm-pack' \
 && rm /tmp/wasm-pack.tar.gz

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY shared shared
COPY server server
COPY loadtest loadtest
COPY horse-code horse-code
COPY riding-test riding-test
COPY horses horses
COPY client client

# Cache mounts keep the cargo registry, build artifacts and wasm-pack's tool
# downloads between builds. Outputs are copied out of the cached target dir.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    --mount=type=cache,target=/root/.cache/.wasm-pack \
    cargo build --release --locked -p gallop-server \
 && cp target/release/gallop-server /usr/local/bin/ \
 && wasm-pack build shared --profile wasm --target web --out-dir ../client/pkg --no-pack -- --features wasm --locked \
 && rm -f client/pkg/.gitignore
# Compressed copies beside what compresses well (pictures already are), for the
# server to send as they are. sw.js isn't among them: the server writes its own.
RUN find client -type f ! -path client/sw.js \( -name '*.js' -o -name '*.css' -o -name '*.html' -o -name '*.json' \
      -o -name '*.svg' -o -name '*.wasm' -o -name '*.webmanifest' \) -exec brotli -q 11 -k {} + -exec gzip -9 -k {} +

# ---- Stage 2: slim runtime image ----
FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979

# CA certificates: TLS to the mail provider.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 gallop
# /handover: a volume (compose) where a stopping server leaves the game for the next one.
RUN mkdir /handover && chown gallop /handover
WORKDIR /app
COPY --from=build /usr/local/bin/gallop-server /app/gallop-server
COPY --from=build /src/client /app/client
COPY horses /app/horses

# The commit it was built from: GitHub's build sets it; /healthz shows it.
ARG GIT_COMMIT=dev
ENV PORT=8080 \
    CLIENT_DIR=/app/client \
    HORSES_DIR=/app/horses \
    GIT_COMMIT=$GIT_COMMIT
EXPOSE 8080
USER gallop
# "unhealthy" in `docker ps` when the game loop hangs (503). Docker doesn't
# restart it for that; a crashed loop ends the server, and that it does.
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --start-interval=1s CMD ["bash", "-c", \
  "exec 3<>/dev/tcp/127.0.0.1/$PORT && printf 'GET /healthz HTTP/1.0\\r\\n\\r\\n' >&3 && head -n 1 <&3 | grep -q ' 200 '"]
CMD ["/app/gallop-server"]
