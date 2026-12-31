defmodule Courses.Repo do
  use Ecto.Repo, otp_app: :courses, adapter: Ecto.Adapters.Postgres
end

defmodule Courses.Registry do
  @moduledoc "The school's registry, a database of its own that the office keeps."
  use Ecto.Repo, otp_app: :courses, adapter: Ecto.Adapters.Postgres
end
