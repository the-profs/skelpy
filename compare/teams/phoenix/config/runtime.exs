import Config

# What the machine says: where the database is, and the port.
config :teams, Teams.Repo,
  url: System.get_env("DATABASE_URL") || "postgres://postgres:postgres@127.0.0.1:5432/teams_phoenix",
  pool_size: String.to_integer(System.get_env("POOL") || "16")

config :teams, TeamsWeb.Endpoint,
  http: [ip: {127, 0, 0, 1}, port: String.to_integer(System.get_env("PORT") || "4000")],
  # Nothing of this program is signed with it: it keeps no session.
  secret_key_base: System.get_env("SECRET_KEY_BASE") || Base.encode64(:crypto.strong_rand_bytes(48))
