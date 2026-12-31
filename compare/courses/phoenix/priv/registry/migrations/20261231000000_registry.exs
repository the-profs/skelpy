defmodule Courses.Registry.Migrations.Registry do
  use Ecto.Migration

  # Who is admitted to which course. It holds no name; the program keeps those.
  def change do
    create table(:registrations, primary_key: false) do
      add :enrolment, :binary_id, primary_key: true
      add :course, :binary_id, null: false
      add :student, :binary_id, null: false
    end
  end
end
