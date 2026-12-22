FROM alpine:3.23
ARG TARGETARCH
WORKDIR /app
COPY --chmod=755 bin/${TARGETARCH}/panel /usr/local/bin/panel
COPY web/dist/ web/dist/
COPY deploy/packages/ deploy/packages/
USER 10001:10001
ENTRYPOINT ["panel"]
