defmodule BookingWeb.PageChannel do
  @moduledoc """
  The page of a window. It hears of what changes before its page is read, so a change committed after the read is in
  its mailbox, and is pushed after the page. It keeps the version of what it shows, and pushes what it is told only
  when it is newer: a change committed before the page was read and heard after is not.
  """
  use Phoenix.Channel
  alias Booking.Desk

  @impl true
  def join("page", _params, socket) do
    person = socket.assigns.person
    Phoenix.PubSub.subscribe(Booking.PubSub, "all")
    Phoenix.PubSub.subscribe(Booking.PubSub, "person:" <> person)
    {page, shown} = Desk.screen(person)
    {:ok, page, assign(socket, :shown, shown)}
  end

  @impl true
  def handle_in(name, args, socket) do
    reply =
      case Desk.call(name, args, socket.assigns) do
        {:ok, value} -> {:ok, %{ok: value}}
        {:reject, why} -> {:error, %{reject: why}}
        :forbidden -> {:error, %{failure: "forbidden"}}
        :malformed -> {:error, %{failure: "malformed"}}
      end

    {:reply, reply, socket}
  end

  @impl true
  def handle_info({:value, name, version, value}, socket) do
    shown = socket.assigns.shown

    if shown[name] >= version do
      {:noreply, socket}
    else
      push(socket, "patch", %{name => value})
      {:noreply, assign(socket, :shown, %{shown | name => version})}
    end
  end

  def handle_info({:slot, slot}, socket) do
    shown = socket.assigns.shown

    case Desk.tell(shown.open_slots, slot) do
      :old ->
        {:noreply, socket}

      {held, last} ->
        row = Map.delete(slot, :version)
        change = if last, do: %{upsert: [row], drop: [last]}, else: %{upsert: [row]}
        push(socket, "patch", %{open_slots: change})
        {:noreply, assign(socket, :shown, %{shown | open_slots: held})}
    end
  end
end
