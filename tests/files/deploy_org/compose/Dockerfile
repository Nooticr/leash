# Written by `leash deploy`. One image for every member of shop, on the engine's:
# each container serves the member its command names.
#
# The engine's image is built once, from Leash's repository:
#   docker build -t leash <the leash repository>
ARG LEASH_IMAGE=leash
FROM ${LEASH_IMAGE}

WORKDIR /app
COPY . /app

# The image is not built if the compiler refuses a member or one of the
# tests fails. Tests play with no model, no key and no network.
RUN leash check /app && leash test /app

# Runs live outside the image, in a volume of the member's own.
VOLUME /runs

# Keys and addresses are the machine's: given when the container starts,
# never copied into the image. `.env` stays out of it.
#   ANTHROPIC_API_KEY        care (agent writer), finance, shipping
#   PAYMENTS_URL             finance (tools payments (its address))

EXPOSE 7700
ENTRYPOINT ["leash"]
CMD ["serve", "/app", "--host", "0.0.0.0", "--port", "7700", "--runs", "/runs"]
