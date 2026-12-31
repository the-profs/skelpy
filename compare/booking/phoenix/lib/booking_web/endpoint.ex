defmodule BookingWeb.Endpoint do
  use Phoenix.Endpoint, otp_app: :booking

  # The windows of the load are not pages of a browser, and say no origin.
  socket "/socket", BookingWeb.UserSocket, websocket: [check_origin: false], longpoll: false
end
