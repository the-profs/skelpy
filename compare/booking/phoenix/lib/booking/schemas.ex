defmodule Booking.Person do
  @moduledoc "A person is a device, known by the hash of its token."
  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "people" do
    field :device, :binary
  end
end

defmodule Booking.Slot do
  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "slots" do
    field :label, :string
    field :seats_left, :integer
    field :version, :integer
  end
end

defmodule Booking.Reservation do
  @moduledoc """
  A guest holds one booking, under their own id. The name and the phone are theirs, and go when they are forgotten.
  """
  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: false}
  schema "bookings" do
    field :slot, :binary_id
    field :party, :integer
    field :state, Ecto.Enum, values: [:Pending, :Confirmed, :Declined, :Cancelled]
    field :name, :string
    field :phone, :string
    field :version, :integer
  end
end

defmodule Booking.Amount do
  @moduledoc "The deposit the host set, and the one guests are quoted, in cents."
  use Ecto.Schema

  @primary_key {:name, :string, autogenerate: false}
  schema "amounts" do
    field :cents, :integer
    field :version, :integer
  end
end
