defmodule Teams.Repo.Migrations.Teams do
  use Ecto.Migration

  def change do
    create table(:people, primary_key: false) do
      add :id, :binary_id, primary_key: true
      add :device, :binary, null: false
    end

    create unique_index(:people, [:device])

    create table(:companies, primary_key: false) do
      add :id, :binary_id, primary_key: true
      add :name, :text, null: false
      add :members, :integer, null: false, default: 0
    end

    create constraint(:companies, :name_is_written, check: "name <> ''")

    create table(:members, primary_key: false) do
      add :id, :binary_id, primary_key: true
      add :company, references(:companies, type: :binary_id), null: false
      add :person, :binary_id, null: false
    end

    create unique_index(:members, [:company, :person])
    create index(:members, [:person, :id])

    # A page shows the projects by their titles, in the order of their characters, as the program sorts a text.
    create table(:projects, primary_key: false) do
      add :id, :binary_id, primary_key: true
      add :company, references(:companies, type: :binary_id), null: false
      add :title, :text, null: false, collation: "C"
      add :done, :boolean, null: false, default: false
    end

    create constraint(:projects, :title_is_written, check: "title <> ''")
    create index(:projects, [:company, :title, :id])
  end
end
