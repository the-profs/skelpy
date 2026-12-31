defmodule Courses.MixProject do
  use Mix.Project

  def project do
    [
      app: :courses,
      version: "0.1.0",
      elixir: "~> 1.18",
      start_permanent: Mix.env() == :prod,
      deps: deps()
    ]
  end

  def application do
    [mod: {Courses.Application, []}, extra_applications: [:logger, :crypto]]
  end

  defp deps do
    [
      {:phoenix, "~> 1.8.19"},
      {:phoenix_pubsub, "~> 2.4"},
      {:bandit, "~> 1.16"},
      {:ecto_sql, "~> 3.15"},
      {:postgrex, "~> 0.23"},
      {:jason, "~> 1.4"}
    ]
  end
end
