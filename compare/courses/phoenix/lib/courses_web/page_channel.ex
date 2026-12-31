defmodule CoursesWeb.PageChannel do
  @moduledoc """
  The page of a window. It hears of what changes before its page is read, so a change committed after the read is in
  its mailbox, and is pushed after the page. It keeps which rows it shows of each list and the version of each, and
  pushes a row it is told only when it is newer: one committed before the page was read and heard after is not.
  """
  use Phoenix.Channel
  alias Courses.School

  @impl true
  def join("page", _params, socket) do
    person = socket.assigns.person
    Phoenix.PubSub.subscribe(Courses.PubSub, "all")
    Phoenix.PubSub.subscribe(Courses.PubSub, "person:" <> person)
    {page, shown} = School.screen(person)
    {:ok, page, assign(socket, :shown, shown)}
  end

  @impl true
  def handle_in(name, args, socket) do
    reply =
      case School.call(name, args, socket.assigns) do
        {:ok, value} -> {:ok, %{ok: value}}
        {:reject, why} -> {:error, %{reject: why}}
        :forbidden -> {:error, %{failure: "forbidden"}}
        :malformed -> {:error, %{failure: "malformed"}}
      end

    {:reply, reply, socket}
  end

  @impl true
  def handle_info({:row, list, id, order, version, row}, socket) do
    shown = socket.assigns.shown

    case School.tell(shown[list], list, id, order, version) do
      :old ->
        {:noreply, socket}

      {held, last} ->
        change = if last, do: %{upsert: [row], drop: [last]}, else: %{upsert: [row]}
        push(socket, "patch", %{list => change})
        {:noreply, assign(socket, :shown, %{shown | list => held})}
    end
  end
end
