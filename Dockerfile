FROM rust:1.100 AS builder

ARG  WORKDIR="/usr/src/hwh-rs-bot"

WORKDIR ${WORKDIR}

RUN apt-get update && apt-get install -y --no-install-recommends \
    cmake=* \
    && apt-get clean \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && \
    cargo build --release --locked && \
    rm -rf src

COPY src ./src

SHELL ["/bin/bash", "-o", "pipefail", "-c"]
RUN rm -rf target/release/.fingerprint/hwh-rs-bot-* target/release/deps/hwh-rs-bot* target/release/deps/hwh_rs_bot* target/release/hwh-rs-bot && \
    touch src/main.rs && \
    cargo build --release --locked && \
    cp target/release/hwh-rs-bot /usr/local/bin/hwh-rs-bot


FROM debian:13.8-slim

ARG  USER_ID="10000"
ARG  GROUP_ID="10001"
ARG  USER_NAME="user"

COPY --from=builder /usr/local/bin/hwh-rs-bot /usr/local/bin/hwh-rs-bot

RUN apt-get update && apt-get install -y --no-install-recommends \
    libssl-dev=* \
    ca-certificates=* \
    && apt-get clean \
    && rm -rf /var/lib/apt/lists/*

RUN groupadd -g "${GROUP_ID}" "${USER_NAME}" && \
    useradd -l -u "${USER_ID}" -m "${USER_NAME}" -g "${USER_NAME}"

RUN chown -R ${USER_NAME} /usr/local/bin/hwh-rs-bot

USER ${USER_NAME}
CMD ["hwh-rs-bot"]
