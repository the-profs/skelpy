defmodule Courses.Application do
  @moduledoc """
  Evening courses of a language school, as projects/courses says them, on Phoenix with PostgreSQL.
  A window is a channel: it is replied the page whole when it joins, and then pushed what changed of what it shows.
  A call is a transaction, and is replied once PostgreSQL has it on disk. What changes the places of a course holds
  the course's row meanwhile, so the seats and the line of a course are changed by one call at a time.
  Calls are told to the windows by the processes that made them, in no order: so a row that changes has a version,
  and a window pushes only what is newer than what it shows.
  The registry is a database of its own: a transaction says what it is to be told, and a process tells it after.
  """
  use Application

  @impl true
  def start(_type, _args) do
    children = [
      Courses.Repo,
      Courses.Registry,
      {Phoenix.PubSub, name: Courses.PubSub},
      Courses.Seated,
      Courses.Registrar,
      CoursesWeb.Endpoint
    ]

    Supervisor.start_link(children, strategy: :one_for_one, name: Courses.Supervisor)
  end
end
