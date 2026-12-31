defmodule Courses.Repo.Migrations.Courses do
  use Ecto.Migration

  def change do
    execute "create type place_state as enum ('Admitted', 'Waiting', 'Withdrawn')", "drop type place_state"

    # A person is a device, known by the hash of its token.
    create table(:people, primary_key: false) do
      add :id, :binary_id, primary_key: true, default: fragment("gen_random_uuid()")
      add :device, :binary, null: false
    end

    create unique_index(:people, [:device])

    # A course, with its teacher. A page shows the first fifty by their titles.
    create table(:courses, primary_key: false) do
      add :id, :binary_id, primary_key: true, default: fragment("gen_random_uuid()")
      add :title, :"text collate \"C\"", null: false
      add :teacher, :binary_id, null: false
    end

    create index(:courses, [:title, :id])

    # The seats a course has left. A page shows those of the first fifty courses that were given seats. The version
    # is one more each time the row changes: a window shows no row older than the one it has.
    create table(:seats, primary_key: false) do
      add :course, :binary_id, primary_key: true
      add :left, :bigint, null: false
      add :since, :"bigint generated always as identity", null: false
      add :version, :integer, null: false, default: 0
    end

    create constraint(:seats, :left_is_not_negative, check: "\"left\" >= 0")
    create index(:seats, [:since])

    # A student's place in a course, in the order the places were asked for. The name and the mark are the student's,
    # and go when the student is forgotten. A student holds one place in a course that is not withdrawn.
    create table(:enrolments, primary_key: false) do
      add :id, :binary_id, primary_key: true, default: fragment("gen_random_uuid()")
      add :turn, :"integer generated always as identity", null: false
      add :course, references(:courses, type: :binary_id), null: false
      add :teacher, :binary_id, null: false
      add :student, :binary_id, null: false
      add :state, :place_state, null: false
      add :name, :text
      add :mark, :integer
      add :registered, :boolean, null: false, default: false
      add :version, :integer, null: false, default: 0
    end

    create constraint(:enrolments, :mark_is_from_1_to_10, check: "mark between 1 and 10")
    create unique_index(:enrolments, [:course, :student], where: "state <> 'Withdrawn'", name: :one_place_in_a_course)
    create index(:enrolments, [:student, :turn])
    create index(:enrolments, [:teacher, :turn])
    create index(:enrolments, [:course, :turn], where: "state = 'Waiting'", name: :the_line_of_a_course)

    # What the registry is still to be told: a student admitted, or a place taken away. Written by the transaction
    # that changes the place, and deleted once the registry holds it.
    create table(:outbox, primary_key: false) do
      add :id, :"bigint generated always as identity", primary_key: true
      add :enrolment, :binary_id, null: false
      add :course, :binary_id
      add :student, :binary_id
      add :adds, :boolean, null: false
    end
  end
end
