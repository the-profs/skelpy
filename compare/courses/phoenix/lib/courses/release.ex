defmodule Courses.Release do
  @moduledoc "What a release runs before it serves: `bin/courses eval Courses.Release.migrate`."

  def migrate do
    Application.load(:courses)

    for repo <- Application.fetch_env!(:courses, :ecto_repos) do
      {:ok, _, _} = Ecto.Migrator.with_repo(repo, &Ecto.Migrator.run(&1, :up, all: true))
    end
  end
end
