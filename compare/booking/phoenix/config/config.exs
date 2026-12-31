import Config

config :booking, ecto_repos: [Booking.Repo]

config :booking, BookingWeb.Endpoint,
  adapter: Bandit.PhoenixAdapter,
  pubsub_server: Booking.PubSub,
  server: true

config :phoenix, :json_library, Jason

config :logger, level: :warning
