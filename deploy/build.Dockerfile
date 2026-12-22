FROM node:24-bookworm-slim AS frontend
WORKDIR /src
COPY web/ .
RUN npm ci --no-audit && npm run build

FROM rust:1.99-bookworm AS rust
RUN apt-get update && apt-get install -y python3-pip && pip install --break-system-packages ziglang==0.14.1 && \
    rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl && \
    ln -s "$(python3 -c 'import ziglang; print(ziglang.__path__[0])')/zig" /usr/local/bin/zig && \
    ln -s "$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/host: //p')/bin/rust-lld" /usr/local/bin/rust-lld && \
    printf '#!/bin/sh\nexec zig cc "$@" -target x86_64-linux-musl\n' >/usr/local/bin/x64-clang && \
    printf '#!/bin/sh\nexec zig cc "$@" -target aarch64-linux-musl\n' >/usr/local/bin/arm-clang && \
    printf '#!/bin/sh\nexec zig ar "$@"\n' >/usr/local/bin/zig-ar && chmod +x /usr/local/bin/*clang /usr/local/bin/zig-ar
ENV CC_x86_64_unknown_linux_musl=x64-clang CC_aarch64_unknown_linux_musl=arm-clang \
    AR_x86_64_unknown_linux_musl=zig-ar AR_aarch64_unknown_linux_musl=zig-ar \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
WORKDIR /src
COPY . .
RUN cargo build --locked --release --target x86_64-unknown-linux-musl --target aarch64-unknown-linux-musl
RUN bash deploy/pack.sh
FROM scratch
COPY --from=frontend /src/dist /web/dist
COPY --from=rust /src/bin /bin
COPY --from=rust /src/deploy/packages /deploy/packages
