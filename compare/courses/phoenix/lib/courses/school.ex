defmodule Courses.School do
  @moduledoc """
  What the office, the students and the teachers do, each committed before it is answered, and what the windows are
  told of it: every window of the courses and of their seats, and a person's own of their places and of their class.
  """
  import Ecto.Query
  alias Courses.{Course, Enrolment, Person, Registrar, Registry, Repo, Seated, Seats}

  @place [:id, :turn, :course, :teacher, :student, :state, :name, :mark, :version]
  # How many rows a page shows of each of its lists.
  @shown %{all_courses: 50, seats_left: 50, mine: 20, my_class: 100}

  @doc "The person of a device, by the hash of its token: made the first time it comes."
  def person_of(token) do
    device = :crypto.hash(:sha256, token)
    known = from(p in Person, where: p.device == ^device, select: p.id)

    with nil <- Repo.one(known) do
      made = [%{id: Ecto.UUID.generate(), device: device}]

      # A device that comes twice at once is made once: the one that finds it made reads it.
      case Repo.insert_all(Person, made, on_conflict: :nothing, conflict_target: :device, returning: [:id]) do
        {1, [%{id: id}]} -> id
        {0, _none} -> Repo.one!(known)
      end
    end
  end

  @doc "The courses whose seats every window shows: the first that were given seats."
  def seats_shown do
    from(s in Seats,
      left_join: c in Course,
      on: c.id == s.course,
      order_by: s.since,
      limit: ^@shown.seats_left,
      select: %{id: s.course, left: s.left, title: c.title, version: s.version}
    )
  end

  @doc """
  The page whole, as its window may see it, and what the window keeps of it: the courses it shows by their titles, and
  the version of each row that changes.
  """
  def screen(person) do
    first = from(c in Course, order_by: [c.title, c.id], limit: ^@shown.all_courses, select: map(c, [:id, :title]))
    places = from(e in Enrolment, order_by: e.turn, select: map(e, @place))

    # One connection reads the four.
    {courses, seats, mine, my_class} =
      Repo.checkout(fn ->
        {Repo.all(first), Repo.all(seats_shown()),
         Repo.all(from(e in places, where: e.student == ^person, limit: ^@shown.mine)),
         Repo.all(from(e in places, where: e.teacher == ^person, limit: ^@shown.my_class))}
      end)

    page = %{
      caller: person,
      all_courses: courses,
      seats_left: Enum.map(seats, &Map.delete(&1, :version)),
      mine: Enum.map(mine, &view(:mine, &1)),
      my_class: Enum.map(my_class, &view(:my_class, &1))
    }

    shown = %{
      all_courses: Map.new(courses, &{&1.id, {&1.title, 0}}),
      seats_left: Map.new(seats, &{&1.id, {0, &1.version}}),
      mine: Map.new(mine, &{&1.id, {&1.turn, &1.version}}),
      my_class: Map.new(my_class, &{&1.id, {&1.turn, &1.version}})
    }

    {page, shown}
  end

  # What a student's page says of a place, and what the teacher's says of it.
  defp view(:mine, place), do: Map.take(place, [:id, :course, :state, :name, :mark])
  defp view(:my_class, place), do: Map.take(place, [:id, :course, :turn, :state, :name, :mark])

  @doc """
  What a window keeps of a list once it is told a row of it, and the row it stops showing for it. A window shows the
  first rows of a list, the courses by their titles and the places by their turn: a row that comes while it has room
  is added, and one that comes before the last it shows takes its place. It is `:old` of a row that is not newer than
  the one the window shows, and of one that comes after the last when there is no room.
  """
  def tell(held, list, id, order, version) do
    most = @shown[list]

    case held do
      %{^id => {_order, shown}} when shown >= version ->
        :old

      %{^id => _} ->
        {%{held | id => {order, version}}, nil}

      _ when map_size(held) < most ->
        {Map.put(held, id, {order, version}), nil}

      _ ->
        {last, {after_all, _version}} = Enum.max_by(held, fn {id, {order, _version}} -> {order, id} end)

        if {order, id} > {after_all, last} do
          :old
        else
          {held |> Map.delete(last) |> Map.put(id, {order, version}), last}
        end
    end
  end

  defp to_all(list, id, order, version, row) do
    Phoenix.PubSub.broadcast(Courses.PubSub, "all", {:row, list, id, order, version, row})
  end

  # A place that changed, told to its student's windows and to its teacher's.
  defp changed(place) do
    for {list, person} <- [mine: place.student, my_class: place.teacher] do
      told = {:row, list, place.id, place.turn, place.version, view(list, place)}
      Phoenix.PubSub.broadcast(Courses.PubSub, "person:" <> person, told)
    end
  end

  # The seats of a course that changed, told to every window when the course is one of those whose seats they show.
  defp seats_changed(course, left, title, version) do
    if Seated.member?(course), do: to_all(:seats_left, course, 0, version, %{id: course, left: left, title: title})
  end

  # The rows a statement came to, each by the names of its columns. The statement is prepared once on a connection.
  defp rows(repo \\ Repo, name, statement, values) do
    %{columns: columns, rows: rows} = repo.query!(statement, values, cache_statement: name)
    Enum.map(rows, &Map.new(Enum.zip(columns, &1)))
  end

  # The place a row of a statement says.
  defp place(row), do: Enrolment |> Repo.load(row) |> Map.take(@place)

  @returned "id, turn, course, teacher, student, state, name, mark, version"

  # A place asked for. One who holds a place in the course is given no other; a seat is taken when the course has one.
  @enrol """
  with held as (
    select 1 from enrolments where course = $1 and student = $2 and state <> 'Withdrawn'
  ), took as (
    update seats set "left" = "left" - 1, version = version + 1
    where course = $1 and "left" > 0 and not exists (select 1 from held)
    returning "left", version
  ), asked as (
    insert into enrolments (course, teacher, student, state, name)
    select $1, $3, $2, (case when exists (select 1 from took) then 'Admitted' else 'Waiting' end)::place_state, $4
    where not exists (select 1 from held)
    returning #{@returned}
  ), told as (
    insert into outbox (enrolment, course, student, adds)
    select id, course, student, true from asked where state = 'Admitted'
  )
  select asked.*, (select "left" from took) as "left", (select version from took) as seats from asked
  """

  # A place given back. A seat it held passes to the first who waits for the course, or back to the course.
  @withdraw """
  with held as (
    select state from enrolments where id = $1
  ), gone as (
    update enrolments e set state = 'Withdrawn', version = e.version + 1 from held
    where e.id = $1 and held.state <> 'Withdrawn'
    returning e.id, e.turn, e.course, e.teacher, e.student, e.state, e.name, e.mark, e.version
  ), promoted as (
    update enrolments set state = 'Admitted', version = version + 1
    where id = (
      select w.id from enrolments w, held
      where held.state = 'Admitted' and w.course = $2 and w.state = 'Waiting' order by w.turn limit 1
    )
    returning #{@returned}
  ), back as (
    update seats s set "left" = s."left" + 1, version = s.version + 1 from held
    where held.state = 'Admitted' and s.course = $2 and not exists (select 1 from promoted)
    returning s."left", s.version
  ), told as (
    insert into outbox (enrolment, course, student, adds)
    select $1, null, null, false from held where held.state = 'Admitted'
    union all
    select id, course, student, true from promoted
  )
  select changed.*, (select state from held) as was, (select "left" from back) as "left",
    (select version from back) as seats
  from (select * from gone union all select * from promoted) changed
  """

  # A mark given by the teacher of the place to a student admitted, with whose the place is.
  @mark """
  with marked as (
    update enrolments set mark = $2, version = version + 1
    where id = $1 and teacher = $3 and state = 'Admitted'
    returning #{@returned}
  )
  select e.teacher as taught_by, marked.* from enrolments e left join marked on true where e.id = $1
  """

  @forget """
  update enrolments set name = null, mark = null, version = version + 1
  where student = $1 and (name is not null or mark is not null)
  returning #{@returned}
  """

  @doc """
  A call of a window: `{:ok, value}`, `{:reject, text}` when the program refuses it, `:forbidden` when the caller may
  not make it, and `:malformed` when no window of the program sends it.
  """
  def call(name, _args, %{operator: false}) when name in ["open_course", "add_seats", "registrations"] do
    :forbidden
  end

  # The office opens a course with its teacher.
  def call("open_course", %{"title" => title, "teacher" => teacher}, _who) when is_binary(title) do
    case id(teacher) do
      {:ok, _teacher} when title == "" ->
        {:reject, "a course needs a title"}

      {:ok, teacher} ->
        opened = [%{title: title, teacher: Ecto.UUID.load!(teacher)}]
        {1, [course]} = Repo.insert_all(Course, opened, returning: [:id, :title])
        to_all(:all_courses, course.id, course.title, 0, Map.take(course, [:id, :title]))
        {:ok, course.id}

      :error ->
        :malformed
    end
  end

  # The office adds seats to a course.
  def call("add_seats", %{"course" => course, "n" => n}, _who) when is_integer(n) do
    case id(course) do
      {:ok, _course} when n < 1 ->
        {:reject, "add at least one seat"}

      {:ok, course} ->
        seats = Seated.add_seats(course, n)
        seats_changed(Ecto.UUID.load!(seats["course"]), seats["left"], seats["title"], seats["version"])
        {:ok, nil}

      :error ->
        :malformed
    end
  end

  # A student asks for a place in a course: a seat is taken, or the student waits. One who holds a place in the course
  # already is given no other, and is not told so.
  def call("enrol", %{"course" => course, "name" => name}, %{person: person}) when is_binary(name) do
    case id(course) do
      {:ok, _course} when name == "" ->
        {:reject, "write your name"}

      {:ok, course} ->
        case Repo.transaction(fn -> enrol(course, Ecto.UUID.dump!(person), name) end) do
          {:ok, {[asked], title}} ->
            place = place(asked)
            changed(place)

            if place.state == :Admitted do
              seats_changed(place.course, asked["left"], title, asked["seats"])
              Registrar.tell()
            end

            {:ok, nil}

          {:ok, {[], _title}} ->
            {:ok, nil}

          {:error, why} ->
            {:reject, why}
        end

      :error ->
        :malformed
    end
  end

  # A student withdraws. A seat held passes to the first who waits for the course, or back to the course.
  def call("withdraw", %{"id" => id}, %{person: person}) do
    with {:ok, id} <- id(id),
         [[course, student]] <- held("held", "select course, student from enrolments where id = $1", [id]),
         true <- Ecto.UUID.load!(student) == person do
      case Repo.transaction(fn -> withdraw(id, course) end) do
        {:ok, {[], _title}} ->
          {:reject, "already withdrawn"}

        {:ok, {[first | _] = told, title}} ->
          told |> Enum.map(&place/1) |> Enum.each(&changed/1)
          if first["left"], do: seats_changed(Ecto.UUID.load!(course), first["left"], title, first["seats"])
          if first["was"] == "Admitted", do: Registrar.tell()
          {:ok, nil}
      end
    else
      :error -> :malformed
      _ -> :forbidden
    end
  end

  # The teacher of the course marks a student admitted to it, from 1 to 10.
  def call("mark", %{"id" => id, "grade" => grade}, %{person: person}) when is_integer(grade) do
    teacher = Ecto.UUID.dump!(person)

    case id(id) do
      {:ok, id} when grade in 1..10 ->
        case rows("mark", @mark, [id, grade, teacher]) do
          [%{"taught_by" => ^teacher, "id" => nil}] -> {:reject, "only a student admitted is marked"}
          [%{"taught_by" => ^teacher} = marked] -> told(place(marked))
          _ -> :forbidden
        end

      {:ok, id} ->
        case held("teacher", "select teacher from enrolments where id = $1", [id]) do
          [[^teacher]] -> {:reject, "a mark is from 1 to 10"}
          _ -> :forbidden
        end

      :error ->
        :malformed
    end
  end

  # A student asks to be forgotten: the name and the marks go, and the place in the course stays.
  def call("forget_me", _args, %{person: person}) do
    for row <- rows("forget_me", @forget, [Ecto.UUID.dump!(person)]), do: changed(place(row))
    {:ok, nil}
  end

  # What the registry holds for a course, for the office.
  def call("registrations", %{"course" => course}, _who) do
    case id(course) do
      {:ok, course} ->
        held = "select enrolment, course, student from registrations where course = $1 order by enrolment"

        {:ok,
         for(
           row <- rows(Registry, "registrations", held, [course]),
           do: Map.new(row, fn {name, id} -> {name, Ecto.UUID.load!(id)} end)
         )}

      :error ->
        :malformed
    end
  end

  def call(_name, _args, _who), do: :malformed

  defp told(place) do
    changed(place)
    {:ok, nil}
  end

  # An id as the database keeps it, from one as a page shows it or without its hyphens.
  defp id(<<_::288>> = id), do: Ecto.UUID.dump(id)
  defp id(<<_::256>> = id), do: Base.decode16(id, case: :lower)
  defp id(_other), do: :error

  # What a statement that reads one row came to.
  defp held(name, statement, values), do: Repo.query!(statement, values, cache_statement: name).rows

  # The course's row is held first: what asks for a place in the course, or gives one back, comes one at a time.
  defp enrol(course, student, name) do
    case held("course", "select teacher, title from courses where id = $1 for update", [course]) do
      [] -> Repo.rollback("no such course")
      [[teacher, title]] -> {rows("enrol", @enrol, [course, student, teacher, name]), title}
    end
  end

  defp withdraw(id, course) do
    [[title]] = held("title", "select title from courses where id = $1 for update", [course])
    {rows("withdraw", @withdraw, [id, course]), title}
  end
end
