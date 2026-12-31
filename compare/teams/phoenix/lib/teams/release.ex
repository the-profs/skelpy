defmodule Teams.Release do
  @moduledoc "What a release runs before it serves: `bin/teams eval Teams.Release.migrate`."

  def migrate do
    Application.load(:teams)

    for repo <- Application.fetch_env!(:teams, :ecto_repos) do
      {:ok, _, _} = Ecto.Migrator.with_repo(repo, &Ecto.Migrator.run(&1, :up, all: true))
    end
  end
end
