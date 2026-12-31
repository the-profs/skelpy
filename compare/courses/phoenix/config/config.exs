import Config

config :courses, ecto_repos: [Courses.Repo, Courses.Registry]

config :courses, CoursesWeb.Endpoint,
  adapter: Bandit.PhoenixAdapter,
  pubsub_server: Courses.PubSub,
  server: true

config :phoenix, :json_library, Jason

config :logger, level: :warning
