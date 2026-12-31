defmodule Teams.Person do
  @moduledoc "A person is a device, known by the hash of its token."
  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "people" do
    field :device, :binary
  end
end

defmodule Teams.Company do
  @moduledoc "A company counts its members, so a page does not read the count from their rows."
  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "companies" do
    field :name, :string
    field :members, :integer
  end
end

defmodule Teams.Member do
  @moduledoc "A member is added by their number, which the program takes as it is typed: it may be no person's yet."
  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "members" do
    field :company, :binary_id
    field :person, :binary_id
  end
end

defmodule Teams.Project do
  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "projects" do
    field :company, :binary_id
    field :title, :string
    field :done, :boolean
  end
end
