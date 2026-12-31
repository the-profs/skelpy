defmodule CoursesWeb.UserSocket do
  @moduledoc """
  A socket is a device, the `device` it is opened with, and the office's when it says the key of the operator.
  """
  use Phoenix.Socket

  channel "page", CoursesWeb.PageChannel

  @impl true
  def connect(%{"device" => token} = params, socket, _connect_info) do
    if token =~ ~r/\A[0-9a-f]{32}\z/ do
      {:ok, assign(socket, person: Courses.School.person_of(token), operator: operator?(params["operator_key"]))}
    else
      :error
    end
  end

  def connect(_params, _socket, _connect_info), do: :error

  @impl true
  def id(_socket), do: nil

  defp operator?(said) when is_binary(said) do
    key = Application.fetch_env!(:courses, :operator_key)
    key != "" and Plug.Crypto.secure_compare(said, key)
  end

  defp operator?(_said), do: false
end
