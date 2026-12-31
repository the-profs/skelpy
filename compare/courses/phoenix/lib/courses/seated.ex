defmodule Courses.Seated do
  @moduledoc """
  The courses whose seats every window shows: the first fifty that were given seats. The office's seats are added
  here, one call at a time, and a course is one of them before the transaction that gives it seats is committed: so
  whatever takes a seat of it after finds it here.
  """
  use GenServer
  alias Courses.{Repo, School}

  @shown 50

  @added """
  with added as (
    insert into seats (course, "left") values ($1, $2)
    on conflict (course) do update set "left" = seats."left" + excluded."left", version = seats.version + 1
    returning course, "left", version, (xmax = 0) as made
  )
  select added.*, (select title from courses where id = added.course) as title from added
  """

  def start_link(_), do: GenServer.start_link(__MODULE__, nil, name: __MODULE__)

  @doc "Whether every window shows the seats of this course."
  def member?(course), do: MapSet.member?(:persistent_term.get(__MODULE__), course)

  @doc "Seats added to a course, and the row of its seats then."
  def add_seats(course, n), do: GenServer.call(__MODULE__, {:add_seats, course, n})

  @impl true
  def init(nil) do
    seated = MapSet.new(Repo.all(School.seats_shown()), & &1.id)
    :persistent_term.put(__MODULE__, seated)
    {:ok, seated}
  end

  @impl true
  def handle_call({:add_seats, course, n}, _from, seated) do
    {:ok, {seats, seated}} =
      Repo.transaction(fn ->
        %{columns: columns, rows: [row]} = Repo.query!(@added, [course, n], cache_statement: "add_seats")
        seats = Map.new(Enum.zip(columns, row))

        if seats["made"] and MapSet.size(seated) < @shown do
          seated = MapSet.put(seated, Ecto.UUID.load!(course))
          :persistent_term.put(__MODULE__, seated)
          {seats, seated}
        else
          {seats, seated}
        end
      end)

    {:reply, seats, seated}
  end
end
