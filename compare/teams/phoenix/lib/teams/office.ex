defmodule Teams.Office do
  @moduledoc """
  What people do with their companies, each committed before it is answered, and what the windows are told of it:
  those at the page of a company of what changed of its projects and its members, and those at a person's first page
  of a company the person is now in.
  """
  import Ecto.Query
  alias Teams.{Company, Member, Person, Project, Repo}

  # How many rows a page shows of each of its lists: the companies of a person, and the first projects of a company
  # by their titles.
  @shown %{mine: 50, all_projects: 100}
  @project [:id, :title, :done]

  # A company made with its first member.
  @opened """
  with company as (
    insert into companies (id, name, members) values (gen_random_uuid(), $1, 1) returning id, name
  ), member as (
    insert into members (id, company, person) select gen_random_uuid(), id, $2 from company returning id, company
  )
  select member.id, member.company from member
  """

  # A member added, when the person is none yet, and the company's count moved with it.
  @added """
  with member as (
    insert into members (id, company, person) values (gen_random_uuid(), $1, $2)
    on conflict (company, person) do nothing
    returning id
  ), company as (
    update companies set members = members + 1 where id = $1 and exists (select 1 from member)
    returning name, members
  )
  select member.id, company.name, company.members from member, company
  """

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

  @doc "The first page of a person, their number and the companies they are in, and what the window keeps of it."
  def start(person) do
    mine =
      from(m in Member,
        join: c in Company,
        on: c.id == m.company,
        where: m.person == ^person,
        order_by: m.id,
        limit: ^@shown.mine,
        select: %{id: m.id, company: m.company, company_name: c.name}
      )

    mine = Repo.all(mine)
    {%{caller: String.replace(person, "-", ""), mine: mine}, %{mine: Map.new(mine, &{&1.id, {0, 0}})}}
  end

  @doc """
  The page of a company, for a member: its name, its first projects by their titles, and how many members it has.
  And what the window keeps of it. Nothing of it is read for a person who is no member.
  """
  def page(person, company) do
    held =
      from(m in Member,
        join: c in Company,
        on: c.id == m.company,
        where: m.company == ^company and m.person == ^person,
        select: map(c, [:id, :name, :members])
      )

    shown = from(p in Project, where: p.company == ^company, order_by: [p.title, p.id], limit: ^@shown.all_projects)

    # One connection reads the two.
    read =
      Repo.checkout(fn ->
        with %{} = here <- Repo.one(held), do: {here, Repo.all(from(p in shown, select: map(p, @project)))}
      end)

    with {%{id: id, name: name, members: members}, projects} <- read do
      keeps = %{members: members, all_projects: Map.new(projects, &{&1.id, {&1.title, further(&1)}})}
      {:ok, %{here: [%{id: id, name: name}], all_projects: projects, members: members}, keeps}
    else
      nil -> :forbidden
    end
  end

  # A project finished is further than one that is not.
  defp further(project), do: if(project.done, do: 1, else: 0)

  @doc """
  What a window keeps of a list once it is told a row of it, and the row it stops showing for it. A window shows the
  first rows of a list: a row that comes while it has room is added, and one that comes before the last it shows
  takes its place. It is `:old` of a row that is no further than the one the window shows, and of one that comes
  after the last when there is no room.
  """
  def tell(held, list, id, order, version) do
    most = @shown[list]

    case held do
      %{^id => {_order, shown}} when shown >= version ->
        :old

      %{^id => _} ->
        {%{held | id => {order, version}}, nil}

      _ when map_size(held) < most ->
        {Map.put(held, id, {order, version}), nil}

      _ ->
        {last, {after_all, _version}} = Enum.max_by(held, fn {id, {order, _version}} -> {order, id} end)

        if {order, id} > {after_all, last} do
          :old
        else
          {held |> Map.delete(last) |> Map.put(id, {order, version}), last}
        end
    end
  end

  # A company a person is now in, told to the person's first page.
  defp joined(person, member) do
    Phoenix.PubSub.broadcast(Teams.PubSub, "start:" <> person, {:row, :mine, member.id, 0, 0, member})
  end

  # A project written, told to the page of its company.
  defp written(company, project) do
    told = {:row, :all_projects, project.id, project.title, further(project), project}
    Phoenix.PubSub.broadcast(Teams.PubSub, "company:" <> company, told)
  end

  @doc "A person makes a company, and is its first member."
  def open_company(%{"name" => ""}, _person), do: {:reject, "write the company's name"}

  def open_company(%{"name" => name}, person) when is_binary(name) do
    %{rows: [[member, company]]} =
      Repo.query!(@opened, [name, Ecto.UUID.dump!(person)], cache_statement: "open_company")

    company = Ecto.UUID.load!(company)
    joined(person, %{id: Ecto.UUID.load!(member), company: company, company_name: name})
    {:ok, company}
  end

  def open_company(_args, _person), do: :malformed

  @doc """
  A call of a window at the page of a company: `{:ok, value}`, `{:reject, text}` when the program refuses it, and
  `:malformed` when no window of the program sends it.
  """
  # A member adds a person by their number. The pair of a company and a person is one row, so a person two members
  # add at once is made a member once, and the company's count moves with it.
  def call("add_member", %{"number" => number}, company) when is_binary(number) do
    case Regex.match?(~r/\A[0-9a-f]{32}\z/, number) && Base.decode16(number, case: :lower) do
      {:ok, person} ->
        case Repo.query!(@added, [Ecto.UUID.dump!(company), person], cache_statement: "add_member").rows do
          [[member, name, members]] ->
            Phoenix.PubSub.broadcast(Teams.PubSub, "company:" <> company, {:value, :members, members, members})
            joined(Ecto.UUID.load!(person), %{id: Ecto.UUID.load!(member), company: company, company_name: name})
            {:ok, nil}

          [] ->
            {:reject, "already a member"}
        end

      false ->
        {:reject, "a number is 32 letters and digits"}
    end
  end

  # A member adds a project to the company their window is in.
  def call("add_project", %{"title" => ""}, _company), do: {:reject, "write the project's title"}

  def call("add_project", %{"title" => title}, company) when is_binary(title) do
    project = %{id: Ecto.UUID.generate(), title: title, done: false}
    Repo.insert_all(Project, [Map.put(project, :company, company)])
    written(company, project)
    {:ok, project.id}
  end

  # A member finishes a project of the company their window is in: one of another company is none here.
  def call("finish", %{"id" => id}, company) when is_binary(id) do
    with {:ok, id} <- Ecto.UUID.cast(id) do
      done = from(p in Project, where: p.id == ^id and p.company == ^company, select: map(p, @project))

      case Repo.update_all(done, set: [done: true]) do
        {0, _} ->
          {:reject, "no such project"}

        {1, [project]} ->
          written(company, project)
          {:ok, nil}
      end
    else
      :error -> :malformed
    end
  end

  def call(_name, _args, _company), do: :malformed
end
