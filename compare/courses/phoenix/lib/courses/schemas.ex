defmodule Courses.Person do
  @moduledoc "A person is a device, known by the hash of its token."
  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "people" do
    field :device, :binary
  end
end

defmodule Courses.Course do
  @moduledoc "A course, with its teacher. It does not change once it is opened."
  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "courses" do
    field :title, :string
    field :teacher, :binary_id
  end
end

defmodule Courses.Seats do
  @moduledoc "The seats a course has left, in the order the courses were given seats."
  use Ecto.Schema

  @primary_key {:course, :binary_id, autogenerate: false}
  schema "seats" do
    field :left, :integer
    field :since, :integer
    field :version, :integer
  end
end

defmodule Courses.Enrolment do
  @moduledoc """
  A student's place in a course, in the order the places were asked for. The name and the mark are the student's, and
  go when the student is forgotten.
  """
  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "enrolments" do
    field :turn, :integer
    field :course, :binary_id
    field :teacher, :binary_id
    field :student, :binary_id
    field :state, Ecto.Enum, values: [:Admitted, :Waiting, :Withdrawn]
    field :name, :string
    field :mark, :integer
    field :version, :integer
  end
end
