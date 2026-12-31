defmodule Booking.Application do
  @moduledoc """
  Evening bookings for one restaurant, as projects/booking/booking.sky says them, on Phoenix with PostgreSQL.
  A window is a channel: it is replied the page whole when it joins, and then pushed what changed of what it shows.
  A call is a transaction, and is replied once PostgreSQL has it on disk.
  Calls are told to the windows by the processes that made them, in no order: so a row that changes has a version,
  and a window pushes only what is newer than what it shows.
  """
  use Application

  @impl true
  def start(_type, _args) do
    children = [
      Booking.Repo,
      {Phoenix.PubSub, name: Booking.PubSub},
      Booking.Shown,
      BookingWeb.Endpoint
    ]

    Supervisor.start_link(children, strategy: :one_for_one, name: Booking.Supervisor)
  end
end
