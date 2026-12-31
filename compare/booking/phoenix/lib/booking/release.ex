defmodule Booking.Release do
  @moduledoc "What a release runs before it serves: `bin/booking eval Booking.Release.migrate`."

  def migrate do
    Application.load(:booking)

    for repo <- Application.fetch_env!(:booking, :ecto_repos) do
      {:ok, _, _} = Ecto.Migrator.with_repo(repo, &Ecto.Migrator.run(&1, :up, all: true))
    end
  end
end
