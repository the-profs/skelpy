defmodule TeamsWeb.UserSocket do
  @moduledoc "A socket is a device, the `device` it is opened with."
  use Phoenix.Socket

  channel "page", TeamsWeb.StartChannel
  channel "in:*", TeamsWeb.CompanyChannel

  @impl true
  def connect(%{"device" => token}, socket, _connect_info) do
    if token =~ ~r/\A[0-9a-f]{32}\z/ do
      {:ok, assign(socket, person: Teams.Office.person_of(token))}
    else
      :error
    end
  end

  def connect(_params, _socket, _connect_info), do: :error

  @impl true
  def id(_socket), do: nil
end
