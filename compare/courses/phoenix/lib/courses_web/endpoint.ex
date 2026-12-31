defmodule CoursesWeb.Endpoint do
  use Phoenix.Endpoint, otp_app: :courses

  # The windows of the load are not pages of a browser, and say no origin.
  socket "/socket", CoursesWeb.UserSocket, websocket: [check_origin: false], longpoll: false
end
