defmodule TeamsWeb.Replies do
  @moduledoc "What a channel replies of a call, and what it pushes of a change."
  import Phoenix.Channel, only: [push: 3]

  def reply(done, socket) do
    reply =
      case done do
        {:ok, value} -> {:ok, %{ok: value}}
        {:reject, why} -> {:error, %{reject: why}}
        :forbidden -> {:error, %{failure: "forbidden"}}
        :malformed -> {:error, %{failure: "malformed"}}
      end

    {:reply, reply, socket}
  end

  @doc """
  What a channel pushes of what its page was told: nothing that is no further than what it shows, which it keeps.
  """
  def told({:value, name, version, value}, socket) do
    shown = socket.assigns.shown

    if shown[name] >= version do
      {:noreply, socket}
    else
      push(socket, "patch", %{name => value})
      {:noreply, Phoenix.Socket.assign(socket, :shown, %{shown | name => version})}
    end
  end

  def told({:row, list, id, order, version, row}, socket) do
    shown = socket.assigns.shown

    case Teams.Office.tell(shown[list], list, id, order, version) do
      :old ->
        {:noreply, socket}

      {held, last} ->
        change = if last, do: %{upsert: [row], drop: [last]}, else: %{upsert: [row]}
        push(socket, "patch", %{list => change})
        {:noreply, Phoenix.Socket.assign(socket, :shown, %{shown | list => held})}
    end
  end
end

defmodule TeamsWeb.StartChannel do
  @moduledoc """
  The first page of a window, its person's companies. It hears of what changes before its page is read, so a change
  committed after the read is in its mailbox, and is pushed after the page: one committed before it and heard after
  is no further than what the page said, and is not pushed.
  """
  use Phoenix.Channel
  alias Teams.Office

  @impl true
  def join("page", _params, socket) do
    person = socket.assigns.person
    Phoenix.PubSub.subscribe(Teams.PubSub, "start:" <> person)
    {page, shown} = Office.start(person)
    {:ok, page, assign(socket, :shown, shown)}
  end

  @impl true
  def handle_in("open_company", args, socket),
    do: TeamsWeb.Replies.reply(Office.open_company(args, socket.assigns.person), socket)

  # A call of a company is made from the page of one.
  def handle_in(name, _args, socket) when name in ["add_member", "add_project", "finish"],
    do: TeamsWeb.Replies.reply(:forbidden, socket)

  def handle_in(_name, _args, socket), do: TeamsWeb.Replies.reply(:malformed, socket)

  @impl true
  def handle_info(told, socket), do: TeamsWeb.Replies.told(told, socket)
end

defmodule TeamsWeb.CompanyChannel do
  @moduledoc """
  The page of a company, which only a member joins: a person who is no member is refused, and reads nothing of it.
  """
  use Phoenix.Channel
  alias Teams.Office

  @impl true
  def join("in:" <> company, _params, socket) do
    with {:ok, company} <- Ecto.UUID.cast(company),
         # It hears of what changes before its page is read, as the first page does: under a name of its own, since a
         # channel already hears what is sent to its topic, and would hear it twice.
         :ok <- Phoenix.PubSub.subscribe(Teams.PubSub, "company:" <> company),
         {:ok, page, shown} <- Office.page(socket.assigns.person, company) do
      {:ok, page, assign(socket, company: company, shown: shown)}
    else
      _refused -> {:error, %{reason: "forbidden"}}
    end
  end

  @impl true
  def handle_in(name, args, socket), do: TeamsWeb.Replies.reply(Office.call(name, args, socket.assigns.company), socket)

  @impl true
  def handle_info(told, socket), do: TeamsWeb.Replies.told(told, socket)
end
