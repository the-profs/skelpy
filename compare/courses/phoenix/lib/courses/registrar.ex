defmodule Courses.Registrar do
  @moduledoc """
  Tells the registry what the outbox holds, in the order it was written, as long as it holds any: the registry is
  written first, and then the outbox says it was. What stops between the two is done again, and says the same.
  """
  use GenServer
  require Logger
  alias Courses.{Registry, Repo}

  def start_link(_), do: GenServer.start_link(__MODULE__, nil, name: __MODULE__)

  @doc "Says the outbox holds something new."
  def tell, do: send(__MODULE__, :tell)

  @impl true
  def init(nil) do
    # What a server that stopped left for the registry is told it now.
    tell()
    {:ok, nil}
  end

  @impl true
  def handle_info(:tell, state) do
    heard()

    try do
      told()
    rescue
      error ->
        Logger.error(Exception.format(:error, error, __STACKTRACE__))
        Process.send_after(self(), :tell, 1000)
    end

    {:noreply, state}
  end

  # Whoever said so while the registry was told is heard now: the outbox is read after they wrote it.
  defp heard do
    receive do
      :tell -> heard()
    after
      0 -> :ok
    end
  end

  defp told do
    read = "select id, enrolment, course, student, adds from outbox order by id limit 500"

    case Repo.query!(read, [], cache_statement: "outbox").rows do
      [] ->
        :ok

      rows ->
        {adds, gone} = Enum.split_with(rows, fn [_id, _enrolment, _course, _student, adds] -> adds end)

        {:ok, _} =
          Registry.transaction(fn ->
            if adds != [],
              do: Registry.query!(add(), [column(adds, 1), column(adds, 2), column(adds, 3)], cache_statement: "add")

            if gone != [], do: Registry.query!(take(), [column(gone, 1)], cache_statement: "take")
          end)

        Repo.query!(done(), [column(rows, 0), column(adds, 1)], cache_statement: "done")
        told()
    end
  end

  defp column(rows, n), do: Enum.map(rows, &Enum.at(&1, n))

  defp add do
    """
    insert into registrations (enrolment, course, student)
    select * from unnest($1::uuid[], $2::uuid[], $3::uuid[]) on conflict (enrolment) do nothing
    """
  end

  defp take, do: "delete from registrations where enrolment = any($1::uuid[])"

  defp done do
    """
    with done as (delete from outbox where id = any($1::bigint[]))
    update enrolments set registered = true where id = any($2::uuid[])
    """
  end
end
