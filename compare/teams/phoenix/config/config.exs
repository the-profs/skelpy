import Config

config :teams, ecto_repos: [Teams.Repo]

config :teams, TeamsWeb.Endpoint,
  adapter: Bandit.PhoenixAdapter,
  pubsub_server: Teams.PubSub,
  server: true

config :phoenix, :json_library, Jason

config :logger, level: :warning
