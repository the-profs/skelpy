defmodule Teams.Application do
  @moduledoc """
  Projects of companies, each company's kept apart, as projects/teams/teams.sky says them, on Phoenix with PostgreSQL.
  A window is a channel, of the first page, a person's companies, or of the page of one company, which only a member
  joins: it is replied the page whole when it joins, and then pushed what changed of what it shows. A call is one
  statement, and is replied once PostgreSQL has it on disk. Every query of a company's rows names the company of
  the channel, which is how one company's rows are kept from another's.
  Calls are told to the windows by the processes that made them, in no order, and all that changes here only grows:
  a project is finished, a company gains a member. So a window pushes only what is further than what it shows.
  """
  use Application

  @impl true
  def start(_type, _args) do
    children = [Teams.Repo, {Phoenix.PubSub, name: Teams.PubSub}, TeamsWeb.Endpoint]
    Supervisor.start_link(children, strategy: :one_for_one, name: Teams.Supervisor)
  end
end
