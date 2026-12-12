-- LiteLLM provider support. LiteLLM talks the OpenAI wire format against a proxy
-- / gateway named by a base URL, so a connected litellm provider stores an
-- api_base alongside its (optional) key. Existing rows default to NULL (direct
-- API / CLI providers do not use it).

ALTER TABLE provider_connections ADD COLUMN api_base TEXT;
