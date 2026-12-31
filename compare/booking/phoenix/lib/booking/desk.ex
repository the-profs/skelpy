defmodule Booking.Desk do
  @moduledoc """
  What the host and the guests do, each a transaction that is committed before it is answered, and what the windows
  are told of it: every window of what changed of the slots and of the deposit, and a guest's own of their booking.
  What is told has the version of its row, and a window pushes it only when it is newer than what it shows.
  """
  import Ecto.Query
  alias Booking.{Amount, Person, Repo, Reservation, Shown, Slot}

  @mine [:id, :party, :state, :name, :version]
  @slot [:id, :label, :seats_left, :version]
  # How many slots a page shows: the first by their labels.
  @shown 12

  @doc "The first slots by their labels, which every window shows."
  def slots_shown, do: from(s in Slot, order_by: [s.label, s.id], limit: @shown, select: map(s, @slot))

  defp to_all(told), do: Phoenix.PubSub.broadcast(Booking.PubSub, "all", told)

  # A slot that changed, told to every window when it is one of those they show.
  defp slot_changed(slot), do: if(Shown.member?(slot.id), do: to_all({:slot, slot}))

  # A booking that changed, told to its guest's windows.
  defp booking_changed(booking) do
    told = {:value, :mine, booking.version, [Map.delete(booking, :version)]}
    Phoenix.PubSub.broadcast(Booking.PubSub, "person:" <> booking.id, told)
  end

  @doc """
  What a window keeps of the slots once it is told one, and the slot it stops showing for it. A window shows the
  first slots by their labels: one that comes while it has room is added, and one that comes before the last it shows
  takes its place. It is `:old` of a slot that is not newer than the one the window shows, and of one that comes
  after the last when there is no room.
  """
  def tell(held, %{id: id, label: label, version: version}) do
    case held do
      %{^id => {_label, shown}} when shown >= version ->
        :old

      %{^id => _} ->
        {%{held | id => {label, version}}, nil}

      _ when map_size(held) < @shown ->
        {Map.put(held, id, {label, version}), nil}

      _ ->
        {last, {after_all, _version}} = Enum.max_by(held, fn {id, {label, _version}} -> {label, id} end)

        if {label, id} > {after_all, last} do
          :old
        else
          {held |> Map.delete(last) |> Map.put(id, {label, version}), last}
        end
    end
  end

  @doc "The person of a device, by the hash of its token: made the first time it comes."
  def person_of(token) do
    device = :crypto.hash(:sha256, token)
    known = from(p in Person, where: p.device == ^device, select: p.id)

    with nil <- Repo.one(known) do
      made = [%{id: Ecto.UUID.generate(), device: device}]

      # A device that comes twice at once is made once: the one that finds it made reads it.
      case Repo.insert_all(Person, made, on_conflict: :nothing, conflict_target: :device, returning: [:id]) do
        {1, [%{id: id}]} -> id
        {0, _none} -> Repo.one!(known)
      end
    end
  end

  @doc """
  The page whole, as its window may see it, and what the window keeps of it: the version of each value that changes,
  and the slots it shows with the version of each.
  """
  def screen(person) do
    # One connection reads the three.
    {{cents, quoted}, slots, mine} =
      Repo.checkout(fn ->
        {Repo.one!(from(a in Amount, where: a.name == "quoted", select: {a.cents, a.version})),
         Repo.all(slots_shown()),
         Repo.all(from(b in Reservation, where: b.id == ^person, select: map(b, @mine)))}
      end)

    page = %{
      quoted: cents,
      open_slots: Enum.map(slots, &Map.delete(&1, :version)),
      mine: Enum.map(mine, &Map.delete(&1, :version))
    }

    shown = %{
      quoted: quoted,
      mine: Enum.max([-1 | Enum.map(mine, & &1.version)]),
      open_slots: Map.new(slots, &{&1.id, {&1.label, &1.version}})
    }

    {page, shown}
  end

  @doc """
  A call of a window: `{:ok, value}`, `{:reject, text}` when the program refuses it, `:forbidden` when the caller may
  not make it, and `:malformed` when no window of the program sends it.
  """
  def call(name, _args, %{operator: false}) when name in ["open_slot", "set_deposit", "publish_deposit"] do
    :forbidden
  end

  # The host opens a slot with a number of seats.
  def call("open_slot", %{"label" => label, "seats" => seats}, _who) when is_binary(label) and is_integer(seats) do
    if seats < 1 do
      {:reject, "a slot needs seats"}
    else
      slot = Shown.open(label, seats)
      slot_changed(slot)
      {:ok, slot.id}
    end
  end

  # The host changes the deposit. Guests keep seeing the quoted one until it is published.
  def call("set_deposit", %{"amount" => cents}, _who) when is_integer(cents) do
    Repo.update_all(from(a in Amount, where: a.name == "deposit"), set: [cents: cents])
    {:ok, nil}
  end

  def call("publish_deposit", _args, _who) do
    {1, [{cents, version}]} =
      from(a in Amount,
        where: a.name == "quoted",
        update: [set: [cents: fragment("(select cents from amounts where name = 'deposit')")], inc: [version: 1]],
        select: {a.cents, a.version}
      )
      |> Repo.update_all([])

    to_all({:value, :quoted, version, cents})
    {:ok, nil}
  end

  # A guest asks for a slot. The booking is written first, which holds its row: a guest who has one is refused, and two
  # requests of one guest come one after the other. The seats are taken when the slot has them, and the booking says so.
  def call("request", %{"slot" => slot, "party" => party, "name" => name, "phone" => phone}, %{person: person})
      when is_binary(slot) and is_integer(party) and is_binary(name) and is_binary(phone) do
    case Ecto.UUID.cast(slot) do
      {:ok, slot} when party >= 1 and party <= 8 ->
        told(Repo.transaction(fn -> request(person, slot, party, name, phone) end))

      {:ok, _slot} ->
        {:reject, "a table seats one to eight"}

      :error ->
        :malformed
    end
  end

  # The guest cancels. The seats go back to the slot.
  def call("cancel", _args, %{person: person}) do
    told(Repo.transaction(fn -> cancel(person) end))
  end

  # The guest asks to be forgotten. The name and the phone go. The seats stay taken.
  def call("forget_me", _args, %{person: person}) do
    forgotten = from(b in Reservation, where: b.id == ^person, select: map(b, @mine))

    case Repo.update_all(forgotten, set: [name: nil, phone: nil], inc: [version: 1]) do
      {1, [booking]} -> booking_changed(booking)
      {0, []} -> :ok
    end

    {:ok, nil}
  end

  def call(_name, _args, _who), do: :malformed

  defp request(person, slot, party, name, phone) do
    pending = :Pending
    asked = %{id: person, slot: slot, party: party, state: pending, name: name, phone: phone}

    again =
      from(b in Reservation,
        where: b.state not in ^[:Pending, :Confirmed],
        update: [set: [slot: ^slot, party: ^party, state: ^pending, name: ^name, phone: ^phone], inc: [version: 1]]
      )

    case Repo.insert_all(Reservation, [asked], on_conflict: again, conflict_target: :id, returning: [:id]) do
      {0, _} ->
        Repo.rollback("you already have a booking")

      {1, _} ->
        seats = from(s in Slot, where: s.id == ^slot and s.seats_left >= ^party, select: map(s, @slot))
        {_, took} = Repo.update_all(seats, inc: [seats_left: -party, version: 1])
        state = if took == [], do: :Declined, else: :Confirmed
        held = from(b in Reservation, where: b.id == ^person, select: map(b, @mine))
        {1, [booking]} = Repo.update_all(held, set: [state: state], inc: [version: 1])
        {List.first(took), booking}
    end
  end

  defp cancel(person) do
    confirmed = :Confirmed
    held = from(b in Reservation, where: b.id == ^person and b.state == ^confirmed, select: map(b, [:slot | @mine]))

    case Repo.update_all(held, set: [state: :Cancelled], inc: [version: 1]) do
      {0, _} ->
        Repo.rollback("nothing to cancel")

      {1, [booking]} ->
        seats = from(s in Slot, where: s.id == ^booking.slot, select: map(s, @slot))
        {_, gave} = Repo.update_all(seats, inc: [seats_left: booking.party, version: 1])
        {List.first(gave), Map.delete(booking, :slot)}
    end
  end

  # What a transaction that changed a slot and a booking came to, said to the windows once it is committed.
  defp told({:ok, {slot, booking}}) do
    if slot, do: slot_changed(slot)
    booking_changed(booking)
    {:ok, nil}
  end

  defp told({:error, why}), do: {:reject, why}
end
