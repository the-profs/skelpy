import Config

# What the machine says: where the database and the registry are, the port, and the key of the office.
config :courses, Courses.Repo,
  url: System.get_env("DATABASE_URL") || "postgres://postgres:postgres@127.0.0.1:5432/courses_phoenix",
  pool_size: String.to_integer(System.get_env("POOL") || "16")

config :courses, Courses.Registry,
  url: System.get_env("REGISTRY_URL") || "postgres://postgres:postgres@127.0.0.1:5432/courses_phoenix_registry",
  pool_size: 2

config :courses, CoursesWeb.Endpoint,
  http: [ip: {127, 0, 0, 1}, port: String.to_integer(System.get_env("PORT") || "4000")],
  # Nothing of this program is signed with it: it keeps no session.
  secret_key_base: System.get_env("SECRET_KEY_BASE") || Base.encode64(:crypto.strong_rand_bytes(48))

config :courses, operator_key: System.get_env("OPERATOR_KEY") || ""
