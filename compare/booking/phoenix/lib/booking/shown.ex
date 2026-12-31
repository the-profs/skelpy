defmodule Booking.Shown do
  @moduledoc """
  The slots every window shows: the first twelve by their labels. The host's slots are opened here, one at a time,
  and a slot is one of them before the transaction that opens it is committed: so whatever takes its seats after
  finds it here. The slot it takes the place of is one of them until then.
  """
  use GenServer
  alias Booking.{Desk, Repo, Slot}

  @shown 12

  def start_link(_), do: GenServer.start_link(__MODULE__, nil, name: __MODULE__)

  @doc "Whether every window shows this slot."
  def member?(id), do: MapSet.member?(:persistent_term.get(__MODULE__), id)

  @doc "A slot opened with a label and a number of seats."
  def open(label, seats), do: GenServer.call(__MODULE__, {:open, label, seats})

  @impl true
  def init(nil) do
    first = for slot <- Repo.all(Desk.slots_shown()), do: {slot.label, slot.id}
    says(first)
    {:ok, first}
  end

  @impl true
  def handle_call({:open, label, seats}, _from, first) do
    slot = %{id: Ecto.UUID.generate(), label: label, seats_left: seats, version: 0}
    with_it = Enum.sort([{label, slot.id} | first])

    {:ok, _} =
      Repo.transaction(fn ->
        Repo.insert_all(Slot, [slot])
        says(with_it)
      end)

    first = Enum.take(with_it, @shown)
    says(first)
    {:reply, slot, first}
  end

  defp says(slots), do: :persistent_term.put(__MODULE__, MapSet.new(slots, fn {_label, id} -> id end))
end
